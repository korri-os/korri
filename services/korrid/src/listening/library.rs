//! Music metadata is read on demand. Queue and history contain source-local ids;
//! only a unique membership can supply a missing album link.
use super::music::{Album, HistoryRow, Track};
use crate::media::problem::{Problem, SourceError};
use korri_surface_treaty::{
    SurfaceAlbumShelf as Shelf, SurfaceListeningAlbum as AlbumRow, SurfaceListeningItem,
    SurfaceListeningTrack as TrackRow, SurfaceOpenAlbum, SurfaceOpenArtist,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
pub(super) enum Read<T> {
    #[default]
    Loading,
    Ready(T),
    Problem(Problem),
}
impl<T> Read<T> {
    fn get(&self) -> Result<&T, Option<Problem>> {
        match self {
            Self::Loading => Err(None),
            Self::Ready(x) => Ok(x),
            Self::Problem(p) => Err(Some(*p)),
        }
    }
}
impl<T> From<Result<T, SourceError>> for Read<T> {
    fn from(result: Result<T, SourceError>) -> Self {
        match result {
            Ok(data) => Self::Ready(data),
            Err(e) => Self::Problem(e.into()),
        }
    }
}
#[derive(Default)]
pub(super) struct Library {
    /// Discovery that created this library. Late reads from a disabled or
    /// replaced source must not populate a new library with the same id.
    pub epoch: u64,
    pub albums: Read<Vec<Album>>,
    pub history: Read<Vec<HistoryRow>>,
    pub tracks: BTreeMap<String, Read<Vec<Track>>>,
    pub history_revision: u64,
}
#[derive(Default)]
pub(super) struct Catalog {
    pub libraries: BTreeMap<String, Library>,
    pub album: Option<String>,
    pub artist: Option<String>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct MusicView {
    pub albums: Option<Shelf>,
    pub recently_played: Option<Shelf>,
    pub artists: Vec<String>,
    pub open_album: Option<SurfaceOpenAlbum>,
    pub open_artist: Option<SurfaceOpenArtist>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Collection {
    Album(String),
    Artist(String),
}

impl Album {
    fn row(&self) -> AlbumRow {
        AlbumRow {
            id: self.id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            year: self.year,
            track_count: self.track_count,
            cover: None,
        }
    }
}
impl Track {
    pub(super) fn row(&self) -> TrackRow {
        TrackRow {
            item: SurfaceListeningItem {
                kind: korri_surface_treaty::SurfaceListeningKind::Track,
                item_id: self.id.clone(),
                album_id: Some(self.album_id.clone()),
                title: self.title.clone(),
                by: self.artist.clone(),
                cover: None,
                position_seconds: 0.,
                duration_seconds: self.duration_seconds,
            },
            track_number: self.track_number,
            playable: !self.releases.is_empty(),
        }
    }
}
impl Library {
    pub fn reads_ready(&self) -> bool {
        matches!(self.albums, Read::Ready(_))
            && matches!(self.history, Read::Ready(_))
            && self.tracks.values().all(|r| matches!(r, Read::Ready(_)))
    }
    pub fn matching<'a, 'b>(&'a self, id: &'b str) -> impl Iterator<Item = &'a Track> + 'b
    where
        'a: 'b,
    {
        self.tracks
            .values()
            .filter_map(|r| r.get().ok())
            .flatten()
            .filter(move |t| t.id == id)
    }
    pub fn ready_tracks(&self, album: &Album) -> Result<&Vec<Track>, Option<Problem>> {
        self.tracks.get(&album.id).ok_or(None)?.get()
    }
    pub fn needs_membership(&self) -> bool {
        self.history
            .get()
            .is_ok_and(|rows| rows.iter().any(|r| r.album_id.is_none()))
    }
    fn recent(&self) -> Result<Vec<AlbumRow>, Option<Problem>> {
        let albums = self.albums.get()?;
        let history = self.history.get()?;
        if self.needs_membership() {
            for a in albums {
                self.ready_tracks(a)?;
            }
        }
        let mut seen = BTreeSet::new();
        Ok(history
            .iter()
            .filter_map(|row| {
                let album = match &row.album_id {
                    Some(id) => id.as_str(),
                    None => {
                        let mut members = self.matching(&row.track_id);
                        let first = members.next()?;
                        if members.any(|t| t.album_id != first.album_id) {
                            return None;
                        }
                        &first.album_id
                    }
                };
                if !seen.insert(album.to_owned()) {
                    return None;
                }
                albums.iter().find(|a| a.id == album).map(Album::row)
            })
            .collect())
    }
}
impl Catalog {
    /// A collection never crosses sources. Equal selectors on two sources are ambiguous.
    pub fn select(&self, collection: &Collection) -> Result<(&str, Vec<&Album>), Option<Problem>> {
        let mut selected = None;
        for (source, library) in &self.libraries {
            let mut found: Vec<_> = library
                .albums
                .get()?
                .iter()
                .filter(|a| match collection {
                    Collection::Album(id) => a.id == *id,
                    Collection::Artist(artist) => a.artist == *artist,
                })
                .collect();
            if found.is_empty() {
                continue;
            }
            if selected.is_some()
                || (matches!(collection, Collection::Album(_)) && found.len() != 1)
            {
                return Err(Some(Problem::SourceUnreachable));
            }
            found.sort_by_key(|a| std::cmp::Reverse(a.year));
            selected = Some((source.as_str(), found));
        }
        selected.ok_or(Some(Problem::SourceUnreachable))
    }
    pub fn collection(
        &self,
        c: &Collection,
    ) -> Result<(&str, Vec<&Album>, Vec<&Track>), Option<Problem>> {
        let (id, albums) = self.select(c)?;
        let mut tracks = Vec::new();
        for a in &albums {
            tracks.extend(self.libraries[id].ready_tracks(a)?);
        }
        Ok((id, albums, tracks))
    }
    /// The artist's album list is already complete. Project each admitted
    /// track list in album order as it arrives. Play and Shuffle use
    /// `collection` instead: they need every album before changing the queue.
    fn artist_page(&self, artist: &str) -> SurfaceOpenArtist {
        let artist = artist.to_owned();
        let (source, albums) = match self.select(&Collection::Artist(artist.clone())) {
            Ok(selected) => selected,
            Err(None) => return SurfaceOpenArtist::Loading { artist },
            Err(Some(problem)) => return SurfaceOpenArtist::Problem { artist, problem },
        };
        let library = &self.libraries[source];
        let mut tracks = Vec::new();
        for album in &albums {
            match library.ready_tracks(album) {
                Ok(rows) => tracks.extend(rows.iter().map(Track::row)),
                Err(None) => (),
                Err(Some(problem)) => return SurfaceOpenArtist::Problem { artist, problem },
            }
        }
        SurfaceOpenArtist::Ready {
            artist,
            albums: albums.into_iter().map(Album::row).collect(),
            tracks,
        }
    }
    pub fn view(&self) -> MusicView {
        if self.libraries.is_empty() {
            return MusicView::default();
        }
        let shelf = |read: Result<Vec<AlbumRow>, Option<Problem>>| {
            Some(match read {
                Ok(albums) => Shelf::Ready { albums },
                Err(None) => Shelf::Loading,
                Err(Some(p)) => Shelf::Problem { problem: p },
            })
        };
        let albums = self.libraries.values().try_fold(Vec::new(), |mut all, l| {
            all.extend(l.albums.get()?.iter().map(Album::row));
            Ok(all)
        });
        let artists = albums
            .as_ref()
            .map(|rows| {
                rows.iter()
                    .map(|a| a.artist.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default();
        let recent = self.libraries.values().try_fold(Vec::new(), |mut all, l| {
            all.extend(l.recent()?);
            Ok(all)
        });
        let open_album =
            self.album
                .as_ref()
                .map(|id| match self.collection(&Collection::Album(id.clone())) {
                    Ok((_, albums, tracks)) => SurfaceOpenAlbum::Ready {
                        album: albums[0].row(),
                        tracks: tracks.into_iter().map(Track::row).collect(),
                    },
                    Err(None) => SurfaceOpenAlbum::Loading {
                        album_id: id.clone(),
                    },
                    Err(Some(p)) => SurfaceOpenAlbum::Problem {
                        album_id: id.clone(),
                        problem: p,
                    },
                });
        let open_artist = self
            .artist
            .as_deref()
            .map(|artist| self.artist_page(artist));
        MusicView {
            albums: shelf(albums),
            artists,
            recently_played: shelf(recent),
            open_album,
            open_artist,
        }
    }
}
