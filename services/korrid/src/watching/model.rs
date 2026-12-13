//! `SurfaceModel.watching` from the session (brief 2026-12-12, section 5,
//! with the owner's words): the item on the screen, the three shelves, the
//! opened movie or show and search, every picture as korrid measured it.

use std::collections::BTreeMap;

use korri_surface_treaty::{
    SurfaceContinueWatchingShelf, SurfaceMovieShelf, SurfaceOpenMovie, SurfaceOpenShow,
    SurfaceShowShelf, SurfaceWatching, SurfaceWatchingEpisode, SurfaceWatchingItem,
    SurfaceWatchingMovie, SurfaceWatchingNow, SurfaceWatchingSearch, SurfaceWatchingSeason,
    SurfaceWatchingShow,
};

use super::{
    pictures::Pictures,
    session::{Actor, Open},
    source::{Episode, Item, Movie, Offer, Show},
};
use crate::media::problem::Problem;

/// One shelf over every source that offers its family: what answered, in
/// the sources' order; loading while a crawl still reads; else the first
/// source's problem. Absent when no source offers it.
enum Shelf<T> {
    Loading,
    Ready(Vec<T>),
    Problem(Problem),
}

fn shelf<T: Clone>(
    offers: &[&Offer],
    reads: &BTreeMap<String, Result<Vec<T>, Problem>>,
    crawling: bool,
) -> Option<Shelf<T>> {
    if offers.is_empty() {
        return None;
    }
    let mut ready: Option<Vec<T>> = None;
    let mut problem = None;
    for offer in offers {
        match reads.get(&offer.id) {
            Some(Ok(rows)) => ready
                .get_or_insert_with(Vec::new)
                .extend(rows.iter().cloned()),
            Some(Err(why)) => {
                problem.get_or_insert(*why);
            }
            None => {}
        }
    }
    Some(match (ready, problem) {
        (Some(rows), _) => Shelf::Ready(rows),
        (None, Some(why)) if !crawling => Shelf::Problem(why),
        _ => Shelf::Loading,
    })
}

pub(super) fn build(actor: &Actor) -> SurfaceWatching {
    let pictures = &*actor.deps.pictures;
    let crawling = actor.crawl.is_some();
    let movie_offers: Vec<&Offer> = actor.offers.iter().filter(|o| o.movies).collect();
    let show_offers: Vec<&Offer> = actor.offers.iter().filter(|o| o.shows).collect();
    let all: Vec<&Offer> = actor.offers.iter().collect();
    SurfaceWatching {
        now: actor.now.as_ref().map(|now| SurfaceWatchingNow {
            item: item(pictures, &now.item, Some(now.position)),
            playing: now.playing,
            problem: now.problem,
        }),
        continue_watching: shelf(&all, &actor.resume, crawling).map(|read| match read {
            Shelf::Loading => SurfaceContinueWatchingShelf::Loading,
            Shelf::Problem(problem) => SurfaceContinueWatchingShelf::Problem { problem },
            // ADR 0123: started items only, the latest first.
            Shelf::Ready(rows) => SurfaceContinueWatchingShelf::Ready {
                items: rows
                    .iter()
                    .filter(|row| !played(row))
                    .map(|row| item(pictures, row, None))
                    .collect(),
            },
        }),
        movies: shelf(&movie_offers, &actor.movies, crawling).map(|read| match read {
            Shelf::Loading => SurfaceMovieShelf::Loading,
            Shelf::Problem(problem) => SurfaceMovieShelf::Problem { problem },
            Shelf::Ready(rows) => SurfaceMovieShelf::Ready {
                movies: rows.iter().map(|m| movie(pictures, m, None)).collect(),
            },
        }),
        shows: shelf(&show_offers, &actor.shows, crawling).map(|read| match read {
            Shelf::Loading => SurfaceShowShelf::Loading,
            Shelf::Problem(problem) => SurfaceShowShelf::Problem { problem },
            Shelf::Ready(rows) => SurfaceShowShelf::Ready {
                shows: rows.iter().map(|s| show(pictures, s)).collect(),
            },
        }),
        open_movie: actor.open_movie.as_ref().map(|open| match open {
            Open::Loading(movie_id) => SurfaceOpenMovie::Loading {
                movie_id: movie_id.clone(),
            },
            Open::Ready(_, facts) => SurfaceOpenMovie::Ready {
                movie: movie(pictures, facts, None),
            },
            Open::Problem(movie_id, problem) => SurfaceOpenMovie::Problem {
                movie_id: movie_id.clone(),
                problem: *problem,
            },
        }),
        open_show: actor.open_show.as_ref().map(|open| match open {
            Open::Loading(show_id) => SurfaceOpenShow::Loading {
                show_id: show_id.clone(),
            },
            Open::Ready(_, page) => SurfaceOpenShow::Ready {
                show: show(pictures, &page.show),
                seasons: page
                    .seasons
                    .iter()
                    .map(|season| SurfaceWatchingSeason {
                        id: season.id.clone(),
                        title: season.title.clone(),
                        season_number: season.season_number,
                    })
                    .collect(),
                episodes: page
                    .episodes
                    .iter()
                    .map(|e| episode(pictures, e, None))
                    .collect(),
            },
            Open::Problem(show_id, problem) => SurfaceOpenShow::Problem {
                show_id: show_id.clone(),
                problem: *problem,
            },
        }),
        search: actor.search.as_ref().map(|open| match open {
            Open::Loading(text) => SurfaceWatchingSearch::Loading { text: text.clone() },
            Open::Ready(text, found) => SurfaceWatchingSearch::Ready {
                text: text.clone(),
                movies: found
                    .movies
                    .iter()
                    .map(|(_, m)| movie(pictures, m, None))
                    .collect(),
                shows: found.shows.iter().map(|(_, s)| show(pictures, s)).collect(),
            },
            Open::Problem(text, problem) => SurfaceWatchingSearch::Problem {
                text: text.clone(),
                problem: *problem,
            },
        }),
    }
}

fn played(row: &Item) -> bool {
    let position = match row {
        Item::Movie { movie } => &movie.position,
        Item::Episode { episode, .. } => &episode.position,
    };
    position.as_ref().is_some_and(|position| position.played)
}

/// An item; `at` is where the one on the screen stands now.
fn item(pictures: &Pictures, row: &Item, at: Option<f64>) -> SurfaceWatchingItem {
    match row {
        Item::Movie { movie: facts } => SurfaceWatchingItem::Movie {
            movie: movie(pictures, facts, at),
        },
        Item::Episode {
            episode: facts,
            show_title,
        } => SurfaceWatchingItem::Episode {
            episode: episode(pictures, facts, at),
            show_title: show_title.clone(),
        },
    }
}

fn cover(pictures: &Pictures, url: &Option<String>) -> Option<korri_surface_treaty::SurfaceMedia> {
    url.as_deref().and_then(|url| pictures.media(url))
}

fn movie(pictures: &Pictures, facts: &Movie, at: Option<f64>) -> SurfaceWatchingMovie {
    let position = facts.position.clone().unwrap_or_default();
    SurfaceWatchingMovie {
        id: facts.id.clone(),
        title: facts.title.clone(),
        year: facts.year,
        duration_seconds: facts.duration_seconds,
        position_seconds: at.unwrap_or(position.seconds),
        played: position.played,
        description: facts.description.clone(),
        cover: cover(pictures, &facts.cover_url),
    }
}

fn show(pictures: &Pictures, facts: &Show) -> SurfaceWatchingShow {
    SurfaceWatchingShow {
        id: facts.id.clone(),
        title: facts.title.clone(),
        year: facts.year,
        description: facts.description.clone(),
        cover: cover(pictures, &facts.cover_url),
    }
}

fn episode(pictures: &Pictures, facts: &Episode, at: Option<f64>) -> SurfaceWatchingEpisode {
    let position = facts.position.clone().unwrap_or_default();
    SurfaceWatchingEpisode {
        id: facts.id.clone(),
        show_id: facts.show_id.clone(),
        season_id: facts.season_id.clone(),
        title: facts.title.clone(),
        season_number: facts.season_number,
        episode_number: facts.episode_number,
        duration_seconds: facts.duration_seconds,
        position_seconds: at.unwrap_or(position.seconds),
        played: position.played,
        description: facts.description.clone(),
        cover: cover(pictures, &facts.cover_url),
    }
}
