//! The surface's End: stop the exact launch and follow it until korrid
//! says it ended.
use super::*;

/// What runs once an End reached Ready again.
type AfterEnd = Box<dyn FnOnce() + Send + 'static>;

/// The Now Playing entry of a local launch korrid reports failed.
///
/// korrid answers `HostLaunchFailed` only from its Failed state, after it
/// cleared the failed unit; it keeps that answer until the next launch or
/// an End resolves it. The surface keeps the entry and holds replacement
/// launches until then. Without this, a dismissed failure left the library
/// looking normal while every launch was dropped without a word (asama,
/// 2026-12-14).
pub(crate) fn failed_local_launch(content: &Content) -> Option<Entry> {
    let Some(SessionStatusOutcome::Err(failure)) = &content.unavailable_session_status else {
        return None;
    };
    if failure.code != "HostLaunchFailed" {
        return None;
    }
    content
        .entries
        .iter()
        .find(|entry| {
            entry.is_now_playing()
                && entry
                    .session()
                    .is_some_and(|session| is_local_catalog_session(session, &content.entries))
        })
        .cloned()
}

impl Launchables {
    pub fn end_session(self: &Arc<Self>, entry: Entry) {
        self.end_session_then(entry, None);
    }

    /// A launch the failed local launch holds: End that exact launch first
    /// (korrid resolves it), then `then`. korrid refuses the End while the
    /// unit may still be live, and the End's failure notice says so.
    pub(crate) fn end_failed_launch_then(self: &Arc<Self>, then: AfterEnd) -> bool {
        let failed = self
            .state()
            .loaded()
            .and_then(|loaded| failed_local_launch(&loaded.content));
        match failed {
            Some(entry) => {
                self.end_session_then(entry, Some(then));
                true
            }
            None => false,
        }
    }

    fn end_session_then(self: &Arc<Self>, entry: Entry, then: Option<AfterEnd>) {
        let (operation, stop_requested, launch_id) = {
            let mut inner = self.lock();
            if !inner.state.is_ready() {
                return;
            }
            let Entry::NowPlaying { session, .. } = &entry else {
                return;
            };
            inner.action_seq += 1;
            let stop_requested = inner.take_state().begin_stopping(&entry);
            inner.publish(stop_requested.clone());
            (inner.action_seq, stop_requested, session.launch_id.clone())
        };
        self.changed();
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = this.korrid.session_end(launch_id).await;
            if operation != this.lock().action_seq {
                return;
            }
            let stopping = stop_requested.with_stop_outcome(&outcome);
            this.publish(stopping.clone());
            if !matches!(outcome, SessionEndOutcome::Ok(_)) {
                return;
            }
            let poll_seq = {
                let mut inner = this.lock();
                inner.stop_poll_seq += 1;
                inner.stop_poll_seq
            };
            let deadline = Instant::now() + STOP_POLL_DEADLINE;
            let current = |this: &Self| {
                let inner = this.lock();
                operation == inner.action_seq && poll_seq == inner.stop_poll_seq
            };
            while current(&this) && Instant::now() < deadline {
                let status = this.session_status_with_timeout().await;
                if !current(&this) {
                    return;
                }
                if is_authoritative_session_status(&status) {
                    let after = stopping.clone().with_status_after_stop(&status);
                    if after.is_ready() {
                        this.publish(after);
                        this.load(false, None).await;
                        if let Some(then) = then {
                            then();
                        }
                        return;
                    }
                }
                let failure_code = status_failure(&status).map(|failure| failure.code.clone());
                if !is_authoritative_session_status(&status)
                    && failure_code.as_deref() != Some("StatusTimeout")
                {
                    let next = this.state().with_status_after_stop(&status);
                    this.publish(next);
                    return;
                }
                tokio::time::sleep(STOP_POLL_INTERVAL).await;
            }
            if !current(&this) {
                return;
            }
            let next = this.state().stop_timed_out();
            this.publish(next);
        });
    }
}
