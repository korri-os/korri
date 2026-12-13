//! The session's reads of its sources: the shelves (every page of movies
//! and shows, and the started items), an opened movie or show, search,
//! the watched mark and the pictures. Reads run outside the actor and come
//! back as `Answer`s; a crawl's answers carry its epoch, so an older crawl
//! changes nothing.

use super::*;
use crate::media::problem::SourceError;

/// Pages read of one shelf at most: a source whose cursor never ends stops
/// here.
const MAX_PAGES: usize = 200;

pub(in crate::watching) enum Answer {
    Offers {
        epoch: u64,
        offers: Vec<Offer>,
    },
    Movies {
        epoch: Option<u64>,
        source: String,
        result: Result<Vec<Movie>, SourceError>,
    },
    Shows {
        epoch: u64,
        source: String,
        result: Result<Vec<Show>, SourceError>,
    },
    Resume {
        epoch: Option<u64>,
        source: String,
        result: Result<Vec<Item>, SourceError>,
    },
    Crawled {
        epoch: u64,
    },
    Show {
        source: String,
        show_id: String,
        result: Result<(Vec<Season>, Vec<Episode>), SourceError>,
    },
    Found {
        text: String,
        results: Vec<(String, Result<super::super::source::Found, SourceError>)>,
    },
    Played {
        source: String,
        item_id: String,
        result: Result<(), SourceError>,
    },
}

/// Every page of one source's movies.
async fn all_movies(source: Arc<dyn Source>, id: String) -> Result<Vec<Movie>, SourceError> {
    let (mut all, mut cursor) = (Vec::new(), None);
    for _ in 0..MAX_PAGES {
        let page = source.movies(&id, cursor).await?;
        all.extend(page.movies);
        cursor = page.cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(all)
}

/// Every page of one source's shows.
async fn all_shows(source: Arc<dyn Source>, id: String) -> Result<Vec<Show>, SourceError> {
    let (mut all, mut cursor) = (Vec::new(), None);
    for _ in 0..MAX_PAGES {
        let page = source.shows(&id, cursor).await?;
        all.extend(page.shows);
        cursor = page.cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(all)
}

/// A failed read, for the log, as the problem a person can act on.
fn problem(source: &str, error: SourceError) -> Problem {
    eprintln!("korrid watching: a read of {source} failed: {error:?}");
    error.into()
}

fn kept<T>(source: &str, result: Result<T, SourceError>) -> Result<T, Problem> {
    result.map_err(|error| problem(source, error))
}

/// PlayShow's rule (ADR 0123): the started episode, else the first
/// unplayed one after the last played, else the first.
pub(in crate::watching) fn pick(episodes: &[Episode]) -> Option<&Episode> {
    let played = |e: &Episode| e.position.as_ref().is_some_and(|p| p.played);
    let started = |e: &Episode| {
        e.position
            .as_ref()
            .is_some_and(|p| !p.played && p.seconds > 0.0)
    };
    if let Some(episode) = episodes.iter().find(|e| started(e)) {
        return Some(episode);
    }
    let after = episodes.iter().rposition(played).map_or(0, |last| last + 1);
    episodes[after.min(episodes.len())..]
        .iter()
        .find(|e| !played(e))
        .or_else(|| episodes.first())
}

impl Actor {
    fn answer_to(&self) -> impl Fn(Answer) + Send + Sync + 'static {
        let tx = self.tx.clone();
        move |answer| {
            let _ = tx.send(Msg::Read(answer));
        }
    }

    /// Read every source's shelves again.
    pub(super) fn start_crawl(&mut self) {
        self.epoch += 1;
        let epoch = self.epoch;
        self.crawl = Some(epoch);
        let (source, send) = (self.deps.source.clone(), self.answer_to());
        tokio::spawn(async move {
            let listed = source.clone();
            let offers = tokio::task::spawn_blocking(move || listed.sources())
                .await
                .unwrap_or_default();
            send(Answer::Offers {
                epoch,
                offers: offers.clone(),
            });
            for offer in offers {
                if offer.movies {
                    let result = all_movies(source.clone(), offer.id.clone()).await;
                    send(Answer::Movies {
                        epoch: Some(epoch),
                        source: offer.id.clone(),
                        result,
                    });
                }
                if offer.shows {
                    let result = all_shows(source.clone(), offer.id.clone()).await;
                    send(Answer::Shows {
                        epoch,
                        source: offer.id.clone(),
                        result,
                    });
                }
                let result = source.resume(&offer.id).await;
                send(Answer::Resume {
                    epoch: Some(epoch),
                    source: offer.id,
                    result,
                });
            }
            send(Answer::Crawled { epoch });
        });
    }

    /// Retry (Velvet's Try again): the shelves are read again, and so are an
    /// opened movie or show and the search that ended in a problem.
    pub(super) fn retry(&mut self) {
        self.start_crawl();
        if let Some(Open::Problem(movie_id, _)) = self.open_movie.clone() {
            // The crawl answers it, as for a movie korrid did not have.
            self.open_movie = Some(Open::Loading(movie_id));
        }
        if let Some(Open::Problem(show_id, _)) = self.open_show.clone() {
            self.open_show(show_id);
        }
        if let Some(Open::Problem(text, _)) = self.search.clone() {
            self.search(text);
        }
    }

    pub(super) fn read_resume(&self, source_id: String) {
        let (source, send) = (self.deps.source.clone(), self.answer_to());
        tokio::spawn(async move {
            let result = source.resume(&source_id).await;
            send(Answer::Resume {
                epoch: None,
                source: source_id,
                result,
            });
        });
    }

    fn read_movies(&self, source_id: String) {
        let (source, send) = (self.deps.source.clone(), self.answer_to());
        tokio::spawn(async move {
            let result = all_movies(source, source_id.clone()).await;
            send(Answer::Movies {
                epoch: None,
                source: source_id,
                result,
            });
        });
    }

    fn read_show(&self, source_id: String, show_id: String) {
        let (source, send) = (self.deps.source.clone(), self.answer_to());
        tokio::spawn(async move {
            let result = async {
                let seasons = source.seasons(&source_id, &show_id).await?;
                let episodes = source.episodes(&source_id, &show_id).await?;
                Ok((seasons, episodes))
            }
            .await;
            send(Answer::Show {
                source: source_id,
                show_id,
                result,
            });
        });
    }

    pub(super) async fn answer(&mut self, answer: Answer) {
        let latest = self.epoch;
        let current = |epoch: Option<u64>| epoch.is_none_or(|epoch| epoch == latest);
        match answer {
            Answer::Offers { epoch, offers } if current(Some(epoch)) => {
                let ids: Vec<&String> = offers.iter().map(|offer| &offer.id).collect();
                self.movies.retain(|id, _| ids.contains(&id));
                self.shows.retain(|id, _| ids.contains(&id));
                self.resume.retain(|id, _| ids.contains(&id));
                self.offers = offers;
            }
            Answer::Movies {
                epoch,
                source,
                result,
            } if current(epoch) => {
                self.movies.insert(source.clone(), kept(&source, result));
            }
            Answer::Shows {
                epoch,
                source,
                result,
            } if current(Some(epoch)) => {
                self.shows.insert(source.clone(), kept(&source, result));
            }
            Answer::Resume {
                epoch,
                source,
                result,
            } if current(epoch) => {
                self.resume.insert(source.clone(), kept(&source, result));
            }
            Answer::Crawled { epoch } if current(Some(epoch)) => self.crawled(),
            Answer::Show {
                source,
                show_id,
                result,
            } => self.show_read(source, show_id, result),
            Answer::Found { text, results } => self.found(text, results),
            Answer::Played {
                source,
                item_id,
                result,
            } => self.played(source, item_id, result),
            _ => {}
        }
        self.fetch_pictures();
    }

    /// Every source answered: an opened movie or show it did not have is a
    /// problem now.
    fn crawled(&mut self) {
        self.crawl = None;
        if let Some(Open::Loading(id)) = self.open_movie.clone() {
            self.open_movie = Some(match self.movie(&id) {
                Some((source, movie)) => Open::Ready(source, movie),
                None => Open::Problem(id, Problem::SourceUnreachable),
            });
        }
        if let Some(Open::Loading(id)) = self.open_show.clone() {
            match self.show_facts(&id) {
                Some((source, _)) => self.read_show(source, id),
                None => self.open_show = Some(Open::Problem(id, Problem::SourceUnreachable)),
            }
        }
    }

    pub(super) fn open_movie(&mut self, movie_id: String) {
        self.open_movie = Some(match self.movie(&movie_id) {
            Some((source, movie)) => Open::Ready(source, movie),
            None => {
                // Not read (yet): read the sources again.
                if self.crawl.is_none() {
                    self.start_crawl();
                }
                Open::Loading(movie_id)
            }
        });
    }

    pub(super) fn open_show(&mut self, show_id: String) {
        let facts = self.show_facts(&show_id);
        self.open_show = Some(Open::Loading(show_id.clone()));
        match facts {
            Some((source, _)) => self.read_show(source, show_id),
            None if self.crawl.is_none() => self.start_crawl(),
            None => {}
        }
    }

    fn show_read(
        &mut self,
        source: String,
        show_id: String,
        result: Result<(Vec<Season>, Vec<Episode>), SourceError>,
    ) {
        let opened = matches!(&self.open_show,
            Some(Open::Loading(id) | Open::Problem(id, _)) if *id == show_id)
            || matches!(&self.open_show, Some(Open::Ready(_, page)) if page.show.id == show_id);
        match result {
            Ok((seasons, episodes)) => {
                self.episodes
                    .insert((source.clone(), show_id.clone()), episodes.clone());
                if let Some((_, show)) = self.show_facts(&show_id).filter(|_| opened) {
                    self.open_show = Some(Open::Ready(
                        source,
                        ShowPage {
                            show,
                            seasons,
                            episodes,
                        },
                    ));
                }
            }
            Err(error) => {
                if opened {
                    self.open_show = Some(Open::Problem(show_id, problem(&source, error)));
                }
            }
        }
    }

    pub(super) async fn play_show(&mut self, show_id: String) {
        let Some((source, show)) = self.show_facts(&show_id) else {
            eprintln!("korrid watching: no show {show_id} is known");
            return;
        };
        let Some(episodes) = self.episodes_of(&source, &show_id).await else {
            return;
        };
        if let Some(episode) = pick(&episodes).cloned() {
            let item = Item::Episode {
                episode,
                show_title: show.title,
            };
            self.report_now(false);
            self.start(source, item, None).await;
        }
    }

    /// The show's episodes, read when korrid has none.
    async fn episodes_of(&mut self, source: &str, show_id: &str) -> Option<Vec<Episode>> {
        let key = (source.to_owned(), show_id.to_owned());
        if let Some(episodes) = self.episodes.get(&key) {
            return Some(episodes.clone());
        }
        match self.deps.source.episodes(source, show_id).await {
            Ok(episodes) => {
                self.episodes.insert(key, episodes.clone());
                Some(episodes)
            }
            Err(error) => {
                eprintln!("korrid watching: episodes.list of {show_id} failed: {error:?}");
                None
            }
        }
    }

    /// The episode after the one on the screen, in its show's order.
    pub(super) async fn next_episode(&mut self) -> Option<(String, Item)> {
        let now = self.now.clone()?;
        let Item::Episode {
            episode,
            show_title,
        } = now.item
        else {
            return None;
        };
        let episodes = self.episodes_of(&now.source, &episode.show_id).await?;
        let at = episodes.iter().position(|e| e.id == episode.id)?;
        let next = episodes.get(at + 1)?.clone();
        Some((
            now.source,
            Item::Episode {
                episode: next,
                show_title,
            },
        ))
    }

    pub(super) fn set_played(&mut self, item_id: String, played: bool) {
        let Some((source_id, _)) = self.find(&item_id) else {
            eprintln!("korrid watching: no movie or episode {item_id} is known");
            return;
        };
        let (source, send) = (self.deps.source.clone(), self.answer_to());
        tokio::spawn(async move {
            let result = source.set_played(&source_id, &item_id, played).await;
            send(Answer::Played {
                source: source_id,
                item_id,
                result,
            });
        });
    }

    /// The mark is the source's: read again the rows it changes.
    fn played(&mut self, source: String, item_id: String, result: Result<(), SourceError>) {
        if let Err(error) = result {
            eprintln!("korrid watching: played.set of {item_id} failed: {error:?}");
            return;
        }
        self.read_resume(source.clone());
        let a_movie = matches!(self.movies.get(&source), Some(Ok(movies)) if movies.iter().any(|m| m.id == item_id));
        if a_movie {
            self.read_movies(source.clone());
        }
        let shows: Vec<String> = self
            .episodes
            .iter()
            .filter(|((id, _), episodes)| *id == source && episodes.iter().any(|e| e.id == item_id))
            .map(|((_, show), _)| show.clone())
            .collect();
        for show in shows {
            self.read_show(source.clone(), show);
        }
    }

    pub(super) fn search(&mut self, text: String) {
        self.search = Some(Open::Loading(text.clone()));
        let sources: Vec<String> = self.offers.iter().map(|offer| offer.id.clone()).collect();
        let (source, send) = (self.deps.source.clone(), self.answer_to());
        tokio::spawn(async move {
            let mut results = Vec::new();
            for id in sources {
                let result = source.search(&id, &text).await;
                results.push((id, result));
            }
            send(Answer::Found { text, results });
        });
    }

    fn found(
        &mut self,
        text: String,
        results: Vec<(String, Result<super::super::source::Found, SourceError>)>,
    ) {
        if !matches!(&self.search, Some(Open::Loading(asked)) if *asked == text) {
            return;
        }
        let mut found = Found::default();
        let mut problem = None;
        let mut answered = false;
        for (source, result) in results {
            match result {
                Ok(result) => {
                    answered = true;
                    found
                        .movies
                        .extend(result.movies.into_iter().map(|m| (source.clone(), m)));
                    found
                        .shows
                        .extend(result.shows.into_iter().map(|s| (source.clone(), s)));
                }
                Err(error) => {
                    let why = self::problem(&source, error);
                    problem.get_or_insert(why);
                }
            }
        }
        self.search = Some(match problem.filter(|_| !answered) {
            Some(problem) => Open::Problem(text, problem),
            None => Open::Ready(text, found),
        });
    }

    // ------------------------------------------------------------ facts

    /// A movie korrid has read, with its source.
    fn movie(&self, id: &str) -> Option<(String, Movie)> {
        let shelf = self
            .movies
            .iter()
            .flat_map(|(source, movies)| movies.iter().flatten().map(move |m| (source, m)));
        let started = self.resume.iter().flat_map(|(source, rows)| {
            rows.iter().flatten().filter_map(move |row| match row {
                Item::Movie { movie } => Some((source, movie)),
                _ => None,
            })
        });
        let searched = match &self.search {
            Some(Open::Ready(_, found)) => found.movies.iter().map(|(s, m)| (s, m)).collect(),
            _ => Vec::new(),
        };
        started
            .chain(shelf)
            .chain(searched)
            .find(|(_, movie)| movie.id == id)
            .map(|(source, movie)| (source.clone(), movie.clone()))
    }

    /// A show's facts: from the shelf, search, or a started episode.
    pub(super) fn show_facts(&self, id: &str) -> Option<(String, Show)> {
        let shelf = self
            .shows
            .iter()
            .flat_map(|(source, shows)| shows.iter().flatten().map(move |s| (source, s)));
        let searched: Vec<(&String, &Show)> = match &self.search {
            Some(Open::Ready(_, found)) => found.shows.iter().map(|(s, show)| (s, show)).collect(),
            _ => Vec::new(),
        };
        if let Some((source, show)) = shelf.chain(searched).find(|(_, show)| show.id == id) {
            return Some((source.clone(), show.clone()));
        }
        if let Some(Open::Ready(source, page)) = &self.open_show {
            if page.show.id == id {
                return Some((source.clone(), page.show.clone()));
            }
        }
        let started = self
            .resume
            .iter()
            .flat_map(|(source, rows)| rows.iter().flatten().map(move |row| (source, row)));
        let now = self.now.iter().map(|now| (&now.source, &now.item));
        now.chain(started).find_map(|(source, row)| match row {
            Item::Episode {
                episode,
                show_title,
            } if episode.show_id == id => Some((
                source.clone(),
                Show {
                    id: id.to_owned(),
                    title: show_title.clone(),
                    year: None,
                    description: None,
                    cover_url: None,
                },
            )),
            _ => None,
        })
    }

    /// A movie or episode korrid has read, with its source.
    pub(super) fn find(&self, id: &str) -> Option<(String, Item)> {
        if let Some(now) = self.now.as_ref().filter(|now| now.item.id() == id) {
            return Some((now.source.clone(), now.item.clone()));
        }
        if let Some((source, movie)) = self.movie(id) {
            return Some((source, Item::Movie { movie }));
        }
        let mut started = self
            .resume
            .iter()
            .flat_map(|(source, rows)| rows.iter().flatten().map(move |row| (source, row)));
        if let Some((source, row)) = started.find(|(_, row)| row.id() == id) {
            return Some((source.clone(), row.clone()));
        }
        self.episodes.iter().find_map(|((source, show), episodes)| {
            let episode = episodes.iter().find(|e| e.id == id)?;
            let (_, facts) = self.show_facts(show)?;
            Some((
                source.clone(),
                Item::Episode {
                    episode: episode.clone(),
                    show_title: facts.title,
                },
            ))
        })
    }

    /// Fetch the pictures korrid shows and does not have yet.
    fn fetch_pictures(&self) {
        let mut wanted: Vec<(String, String)> = Vec::new();
        for (source, movies) in &self.movies {
            for movie in movies.iter().flatten() {
                wanted.extend(movie.cover_url.clone().map(|url| (source.clone(), url)));
            }
        }
        for (source, shows) in &self.shows {
            for show in shows.iter().flatten() {
                wanted.extend(show.cover_url.clone().map(|url| (source.clone(), url)));
            }
        }
        for (source, rows) in &self.resume {
            for row in rows.iter().flatten() {
                let cover = match row {
                    Item::Movie { movie } => &movie.cover_url,
                    Item::Episode { episode, .. } => &episode.cover_url,
                };
                wanted.extend(cover.clone().map(|url| (source.clone(), url)));
            }
        }
        if let Some(Open::Ready(source, page)) = &self.open_show {
            for episode in &page.episodes {
                wanted.extend(episode.cover_url.clone().map(|url| (source.clone(), url)));
            }
        }
        if let Some(Open::Ready(_, found)) = &self.search {
            for (source, movie) in &found.movies {
                wanted.extend(movie.cover_url.clone().map(|url| (source.clone(), url)));
            }
            for (source, show) in &found.shows {
                wanted.extend(show.cover_url.clone().map(|url| (source.clone(), url)));
            }
        }
        let claimed = self
            .deps
            .pictures
            .claim(wanted.iter().map(|(_, url)| url.clone()));
        if claimed.is_empty() {
            return;
        }
        let jobs: Vec<(String, String)> = wanted
            .into_iter()
            .filter(|(_, url)| claimed.contains(url))
            .collect();
        let (pictures, fetch, tx) = (
            self.deps.pictures.clone(),
            self.deps.fetch.clone(),
            self.tx.clone(),
        );
        tokio::spawn(async move {
            let mut done = std::collections::BTreeSet::new();
            for (source, url) in jobs {
                if !done.insert(url.clone()) {
                    continue;
                }
                match fetch(source, url.clone()).await {
                    Ok(bytes) => {
                        if pictures.store(&url, bytes) {
                            let _ = tx.send(Msg::Pictures);
                        } else {
                            eprintln!("korrid watching: a picture is not one korrid can show");
                        }
                    }
                    Err(error) => {
                        eprintln!("korrid watching: a picture did not arrive: {error}");
                        pictures.failed(&url);
                    }
                }
            }
        });
    }
}
