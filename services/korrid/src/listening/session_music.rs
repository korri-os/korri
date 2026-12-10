//! The music side of the session. Reads happen outside the actor; only its
//! current source libraries can change a page or start a pending collection.
use super::super::music_report::heard_now;
use super::*;
use crate::listening::{
    library::{Catalog, Collection, Library, Read},
    music::{Album, HistoryRow, Track, TrackEvent},
};
use rand::seq::SliceRandom;
use std::collections::{BTreeSet, VecDeque};

#[derive(Clone, Debug, PartialEq)]
pub enum MusicRequest {
    Open(Collection),
    Play {
        collection: Collection,
        from: Option<String>,
        shuffle: bool,
    },
    More {
        item: String,
        next: bool,
    },
}
// The bound applies across artist pages, detail, history and restore, even
// while requests from a previous library generation are finishing.
const MAX_TRACK_READS: usize = 4;

#[derive(Default)]
pub(in crate::listening) struct Music {
    pub catalog: Catalog,
    epoch: u64,
    active_track_reads: usize,
    pub(super) pending: Option<MusicRequest>,
    // Occurrence metadata only. Queue order and identity belong to Kept. After
    // restart, recover links only when album membership is unambiguous.
    pub planned: VecDeque<Track>,
    pub audible: Option<(String, TrackEvent)>,
}
#[derive(Clone, Copy)]
pub(super) enum Refresh {
    All,
    Failed,
}
pub(super) enum Update {
    Sources(Vec<String>, Refresh),
    Albums(String, Result<Vec<Album>, SourceError>),
    Tracks(String, String, Result<Vec<Track>, SourceError>),
    History(String, u64, Result<Vec<HistoryRow>, SourceError>),
    Reported(String),
}
async fn albums(source: &dyn Source, id: &str) -> Result<Vec<Album>, SourceError> {
    let mut cursors = BTreeSet::new();
    let mut cursor = None;
    let mut all = Vec::new();
    let mut ids = BTreeSet::new();
    loop {
        let page = source.albums(id, cursor).await?;
        if page.albums.iter().any(|a| !ids.insert(a.id.clone())) {
            return Err(SourceError::Failed("duplicate album".into()));
        }
        all.extend(page.albums);
        cursor = page.cursor;
        match &cursor {
            None => return Ok(all),
            Some(key) if cursors.insert(key.clone()) => (),
            _ => return Err(SourceError::Failed("repeated album cursor".into())),
        }
    }
}
impl Actor {
    pub(crate) fn queue_track(&self, index: usize, id: &str) -> Option<(&Track, Option<&str>)> {
        let lib = self
            .music
            .catalog
            .libraries
            .get(self.kept.source_id.as_deref()?)?;
        if let Some(t) = self.music.planned.get(index).filter(|t| t.id == id) {
            let t = lib
                .tracks
                .get(&t.album_id)
                .and_then(|r| {
                    if let Read::Ready(rows) = r {
                        rows.iter().find(|x| x.id == id)
                    } else {
                        None
                    }
                })
                .unwrap_or(t);
            return Some((t, Some(&t.album_id)));
        }
        let mut found = lib.matching(id);
        let first = found.next()?;
        let complete = matches!(&lib.albums,Read::Ready(rows) if rows.iter().all(|a|matches!(lib.tracks.get(&a.id),Some(Read::Ready(_)))));
        Some((
            first,
            (complete && found.all(|t| t.album_id == first.album_id))
                .then_some(first.album_id.as_str()),
        ))
    }
    pub(super) fn refresh_music(&mut self) {
        let mode = if self
            .music
            .catalog
            .libraries
            .values()
            .all(Library::reads_ready)
        {
            Refresh::All
        } else {
            Refresh::Failed
        };
        self.music_crawl(mode);
    }
    pub(super) fn music_crawl(&mut self, mode: Refresh) {
        self.music.epoch += 1;
        let (epoch, source, tx) = (self.music.epoch, self.deps.source.clone(), self.tx.clone());
        tokio::spawn(async move {
            if let Ok(ids) = tokio::task::spawn_blocking(move || source.music_sources()).await {
                let _ = tx.send(Msg::Music(epoch, Update::Sources(ids, mode)));
            }
        });
    }
    fn album_read(&self, id: String, epoch: u64) {
        let (source, tx) = (self.deps.source.clone(), self.tx.clone());
        tokio::spawn(async move {
            let rows = albums(source.as_ref(), &id).await;
            let _ = tx.send(Msg::Music(epoch, Update::Albums(id, rows)));
        });
    }
    /// In retry mode retained libraries keep successful and in-flight reads.
    /// New sources, or a full refresh for fresh release formats, start empty.
    fn reconcile_sources(&mut self, ids: Vec<String>, mode: Refresh) {
        self.music
            .catalog
            .libraries
            .retain(|id, _| ids.contains(id));
        let epoch = self.music.epoch;
        for id in ids {
            if let Some(lib) = self
                .music
                .catalog
                .libraries
                .get_mut(&id)
                .filter(|_| matches!(mode, Refresh::Failed))
            {
                lib.tracks.retain(|_, r| !matches!(r, Read::Problem(_)));
                if matches!(lib.albums, Read::Problem(_)) {
                    lib.albums = Read::Loading;
                    let generation = lib.epoch;
                    self.album_read(id, generation);
                } else if matches!(lib.history, Read::Problem(_)) {
                    lib.history = Read::Loading;
                    self.history_read(id);
                }
            } else {
                self.music.catalog.libraries.insert(
                    id.clone(),
                    Library {
                        epoch,
                        ..Default::default()
                    },
                );
                self.album_read(id, epoch);
            }
        }
    }
    fn reopen(&mut self, collection: Collection) {
        let c = &mut self.music.catalog;
        if let Ok((source, albums)) = c.select(&collection) {
            let source = source.to_owned();
            let ids: BTreeSet<_> = albums.iter().map(|a| a.id.clone()).collect();
            c.libraries
                .get_mut(&source)
                .unwrap()
                .tracks
                .retain(|id, r| !(ids.contains(id) && matches!(r, Read::Problem(_))));
        }
        match collection {
            Collection::Album(id) => c.album = Some(id),
            Collection::Artist(id) => c.artist = Some(id),
        }
    }
    fn history_read(&mut self, id: String) {
        let Some(lib) = self.music.catalog.libraries.get_mut(&id) else {
            return;
        };
        lib.history_revision += 1;
        let (epoch, rev, source, tx) = (
            lib.epoch,
            lib.history_revision,
            self.deps.source.clone(),
            self.tx.clone(),
        );
        tokio::spawn(async move {
            let rows = source.history(&id).await;
            let _ = tx.send(Msg::Music(epoch, Update::History(id, rev, rows)));
        });
    }
    pub(super) async fn music_answer(&mut self, epoch: u64, update: Update) {
        let finished_track_read = matches!(update, Update::Tracks(..));
        if finished_track_read {
            self.music.active_track_reads -= 1;
        }
        let current = match &update {
            Update::Sources(..) => Some(self.music.epoch),
            Update::Albums(id, _) | Update::Tracks(id, ..) | Update::History(id, ..) => {
                self.music.catalog.libraries.get(id).map(|lib| lib.epoch)
            }
            Update::Reported(id) => {
                self.history_read(id.clone());
                return;
            }
        };
        if current != Some(epoch) {
            if finished_track_read {
                self.need_tracks();
            }
            return;
        }
        let libs = &mut self.music.catalog.libraries;
        match update {
            Update::Sources(ids, mode) => self.reconcile_sources(ids, mode),
            Update::Albums(id, rows) => {
                if let Some(lib) = libs.get_mut(&id) {
                    lib.albums = rows.into();
                    if matches!(lib.albums, Read::Ready(_))
                        && !matches!(lib.history, Read::Ready(_))
                    {
                        self.history_read(id);
                    }
                }
            }
            Update::Tracks(id, album, rows) => {
                if let Some(l) = libs.get_mut(&id) {
                    l.tracks.insert(album, rows.into());
                }
            }
            Update::History(id, rev, rows) => {
                if let Some(l) = libs.get_mut(&id).filter(|l| l.history_revision == rev) {
                    l.history = rows.into();
                }
            }
            Update::Reported(_) => unreachable!(),
        }
        self.need_tracks();
        self.play_pending().await;
    }
    fn need_tracks(&mut self) {
        if self.music.active_track_reads == MAX_TRACK_READS {
            return;
        }
        let c = &self.music.catalog;
        let collections = c
            .album
            .clone()
            .map(Collection::Album)
            .into_iter()
            .chain(c.artist.clone().map(Collection::Artist))
            .chain(self.music.pending.iter().filter_map(|r| match r {
                MusicRequest::Play { collection, .. } => Some(collection.clone()),
                _ => None,
            }));
        let mut needed: BTreeSet<(String, String)> = BTreeSet::new();
        if let Some(source) = &self.kept.source_id {
            needed.extend(
                self.music
                    .planned
                    .iter()
                    .map(|t| (source.clone(), t.album_id.clone())),
            );
        }
        for key in collections {
            if let Ok((id, albums)) = c.select(&key) {
                needed.extend(albums.into_iter().map(|a| (id.to_owned(), a.id.clone())));
            }
        }
        for (id, lib) in &mut self.music.catalog.libraries {
            let Read::Ready(albums) = &lib.albums else {
                continue;
            };
            let restore = self.kept.source_id.as_ref() == Some(id)
                && self.music.planned.len() != 1 + self.kept.queue.up_next.len();
            let all = restore || lib.needs_membership();
            for album in albums {
                if lib.tracks.contains_key(&album.id)
                    || !(all || needed.contains(&(id.clone(), album.id.clone())))
                {
                    continue;
                }
                lib.tracks.insert(album.id.clone(), Read::Loading);
                let (source, tx) = (self.deps.source.clone(), self.tx.clone());
                let (epoch, id, album) = (lib.epoch, id.clone(), album.clone());
                self.music.active_track_reads += 1;
                tokio::spawn(async move {
                    let rows = source.tracks(&id, &album).await;
                    let _ = tx.send(Msg::Music(epoch, Update::Tracks(id, album.id, rows)));
                });
                if self.music.active_track_reads == MAX_TRACK_READS {
                    return;
                }
            }
        }
    }
    pub(super) async fn music_request(&mut self, request: MusicRequest) {
        match request {
            MusicRequest::Open(collection) => self.reopen(collection),
            MusicRequest::More { item, next } => {
                if self.more(&item, next) && self.playing {
                    self.hand_next().await;
                }
                return;
            }
            play => self.music.pending = Some(play),
        }
        self.need_tracks();
        self.play_pending().await;
    }
    async fn play_pending(&mut self) {
        let Some(MusicRequest::Play {
            collection,
            from,
            shuffle,
        }) = &self.music.pending
        else {
            return;
        };
        let (id, _, tracks) = match self.music.catalog.collection(collection) {
            Ok(rows) => rows,
            Err(None) => return,
            Err(Some(_)) => {
                self.music.pending = None;
                return;
            }
        };
        let start = match from {
            Some(id) => tracks
                .iter()
                .position(|t| t.id == *id && !t.releases.is_empty()),
            None => Some(0),
        };
        let mut tracks: Vec<_> = start
            .into_iter()
            .flat_map(|i| tracks[i..].iter())
            .filter(|t| !t.releases.is_empty())
            .map(|t| (*t).clone())
            .collect();
        if *shuffle {
            tracks.shuffle(&mut rand::rng());
        }
        let source = id.to_owned();
        self.music.pending = None;
        let Some(first) = tracks.first().map(|t| t.id.clone()) else {
            return;
        };
        self.leave_current();
        self.kept.source_id = Some(source);
        self.kept.release_id = None;
        self.kept.queue = Queue {
            now: Some(first.clone()),
            up_next: tracks.iter().skip(1).map(|t| t.id.clone()).collect(),
            handed_next: None,
        };
        self.music.planned = tracks.into();
        self.start_item(first, None).await;
    }
    fn more(&mut self, item: &str, next: bool) -> bool {
        let active = self.kept.source_id.as_deref();
        let mut matches = self
            .music
            .catalog
            .libraries
            .iter()
            .filter(|(id, _)| active.is_none_or(|a| a == *id))
            .flat_map(|(id, lib)| {
                lib.matching(item)
                    .filter(|t| !t.releases.is_empty())
                    .map(move |t| (id, t))
            });
        let Some((source, t)) = matches.next() else {
            return false;
        };
        if matches.any(|(s, _)| s != source) {
            return false;
        }
        drop(matches);
        let t = t.clone();
        let q = &mut self.kept.queue;
        if q.is_empty() {
            self.kept.source_id = Some(source.clone());
            self.kept.release_id = Some(t.releases[0].id.clone());
            self.kept.position_seconds = 0.;
            self.duration = t.duration_seconds;
            q.now = Some(t.id.clone());
            self.kept.paused = true;
            self.music.planned = VecDeque::from([t]);
        } else {
            if !next && q.up_next.contains(&t.id) {
                return false;
            }
            let planned = self.music.planned.len() == q.up_next.len() + 1;
            if next {
                for i in (0..q.up_next.len()).rev() {
                    if q.up_next[i] == item {
                        q.up_next.remove(i);
                        if planned {
                            self.music.planned.remove(i + 1);
                        }
                    }
                }
                q.up_next.insert(0, t.id.clone());
                if planned {
                    self.music.planned.insert(1, t);
                }
            } else {
                q.up_next.push(t.id.clone());
                if planned {
                    self.music.planned.push_back(t);
                }
            }
        }
        self.persist();
        true
    }
}

impl Actor {
    pub(super) fn first_heard(&mut self, id: &str) {
        if self.music.audible.is_some() {
            return;
        }
        let Some(source) = self.kept.source_id.as_deref() else {
            return;
        };
        if !self.music.catalog.libraries.contains_key(source) {
            return;
        }
        let album = self.queue_track(0, id).and_then(|(_, album)| album);
        self.music.audible = Some((source.to_owned(), heard_now(id, album)));
    }
    pub(super) fn finish_heard(&mut self, completed: bool) {
        let Some((id, mut event)) = self.music.audible.take() else {
            return;
        };
        let (source, name, tx) = (
            self.deps.source.clone(),
            self.deps.device_name.clone(),
            self.tx.clone(),
        );
        tokio::spawn(async move {
            event.device_id = tokio::task::spawn_blocking(move || name())
                .await
                .unwrap_or_default();
            if event.device_id.is_empty() {
                return;
            }
            event.completed = completed;
            let result = source.report_track(&id, event.clone()).await;
            let ok = match result {
                Ok(()) => true,
                Err(SourceError::Unreachable) => source.report_track(&id, event).await.is_ok(),
                Err(_) => false,
            };
            if ok {
                let _ = tx.send(Msg::Music(0, Update::Reported(id)));
            }
        });
    }
    pub(super) fn leave_current(&mut self) {
        self.finish_heard(false);
        self.report_current(false);
    }
}
