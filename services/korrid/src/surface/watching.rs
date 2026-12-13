//! Watching in the surface model (ADR 0123): `SurfaceModel.watching` from
//! the session, and the eleven watching requests handed to it. The session
//! is read through `WatchingAccess`, as listening's is; a host without
//! watching publishes no `watching`.

use std::sync::Arc;

use korri_surface_treaty::{SurfaceRequest, SurfaceWatching};
use tokio::sync::watch;

use super::Notify;
use crate::watching::session::{Request, Session};

/// The device's watching session, read in process (lib.rs).
pub(crate) trait WatchingAccess: Send + Sync {
    fn model(&self) -> SurfaceWatching;
    fn changes(&self) -> watch::Receiver<SurfaceWatching>;
    fn perform(&self, request: Request);
    /// A person asked to try again.
    fn refresh(&self);
}

impl WatchingAccess for Session {
    fn model(&self) -> SurfaceWatching {
        Session::model(self)
    }
    fn changes(&self) -> watch::Receiver<SurfaceWatching> {
        Session::changes(self)
    }
    fn perform(&self, request: Request) {
        Session::perform(self, request)
    }
    fn refresh(&self) {
        Session::refresh(self)
    }
}

pub struct Watching {
    access: Option<Arc<dyn WatchingAccess>>,
    notify: Notify,
}

impl Watching {
    pub(crate) fn new(access: Option<Arc<dyn WatchingAccess>>, notify: Notify) -> Arc<Self> {
        Arc::new(Self { access, notify })
    }

    /// Republish the model whenever the session changes.
    pub(crate) fn start(&self) {
        let Some(access) = self.access.clone() else {
            return;
        };
        let (mut changes, notify) = (access.changes(), self.notify.clone());
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                notify();
            }
        });
    }

    /// `SurfaceModel.watching`.
    pub fn model(&self) -> Option<SurfaceWatching> {
        Some(self.access.as_ref()?.model())
    }

    /// Retry and Reload: read the sources again.
    pub fn refresh_for(&self, request: &SurfaceRequest) {
        if matches!(request, SurfaceRequest::Retry | SurfaceRequest::Reload) {
            if let Some(access) = &self.access {
                access.refresh();
            }
        }
    }

    /// The watching requests go to the session; any other comes back.
    pub fn try_perform(&self, request: SurfaceRequest) -> Result<(), SurfaceRequest> {
        let request = match request {
            SurfaceRequest::OpenMovie { movie_id } => Request::OpenMovie { movie_id },
            SurfaceRequest::OpenShow { show_id } => Request::OpenShow { show_id },
            SurfaceRequest::PlayWatching { item_id } => Request::Play { item_id },
            SurfaceRequest::PlayShow { show_id } => Request::PlayShow { show_id },
            SurfaceRequest::PauseWatching => Request::Pause,
            SurfaceRequest::ResumeWatching => Request::Resume,
            SurfaceRequest::SeekWatching { seconds } => Request::Seek { seconds },
            SurfaceRequest::StopWatching => Request::Stop,
            SurfaceRequest::NextWatching => Request::Next,
            SurfaceRequest::SetPlayed { item_id, played } => Request::SetPlayed { item_id, played },
            SurfaceRequest::SearchWatching { text } => Request::Search { text },
            other => return Err(other),
        };
        if let Some(access) = &self.access {
            access.perform(request);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Recording(Mutex<Vec<Request>>, watch::Sender<SurfaceWatching>);

    impl WatchingAccess for Recording {
        fn model(&self) -> SurfaceWatching {
            self.1.borrow().clone()
        }
        fn changes(&self) -> watch::Receiver<SurfaceWatching> {
            self.1.subscribe()
        }
        fn perform(&self, request: Request) {
            self.0.lock().unwrap().push(request);
        }
        fn refresh(&self) {}
    }

    #[test]
    fn the_watching_requests_reach_the_session_and_others_come_back() {
        let access = Arc::new(Recording(
            Mutex::default(),
            watch::channel(SurfaceWatching::default()).0,
        ));
        let watching = Watching::new(Some(access.clone()), Arc::new(|| {}));
        assert_eq!(watching.model(), Some(SurfaceWatching::default()));
        for request in [
            SurfaceRequest::PlayShow {
                show_id: "s".into(),
            },
            SurfaceRequest::SetPlayed {
                item_id: "m".into(),
                played: true,
            },
            SurfaceRequest::SearchWatching { text: "a".into() },
            SurfaceRequest::StopWatching,
        ] {
            watching.try_perform(request).unwrap();
        }
        assert!(watching
            .try_perform(SurfaceRequest::PauseListening)
            .is_err());
        assert_eq!(
            *access.0.lock().unwrap(),
            [
                Request::PlayShow {
                    show_id: "s".into()
                },
                Request::SetPlayed {
                    item_id: "m".into(),
                    played: true
                },
                Request::Search { text: "a".into() },
                Request::Stop,
            ]
        );
        assert_eq!(Watching::new(None, Arc::new(|| {})).model(), None);
    }
}
