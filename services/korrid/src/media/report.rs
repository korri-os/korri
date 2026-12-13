//! When korrid reports playback to the source (ADR 0106, ADR 0123): on pause, on
//! seek, at an item's end (played), and every 30 s while playing (the
//! owner's recorded guess, 2026-12-08). Pure: the session asks, with the
//! time its clock gives.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The period of reports while an item plays.
pub const EVERY: Duration = Duration::from_secs(30);

/// The session's time, so a test can move it.
pub trait Clock: Send + Sync {
    fn now(&self) -> Duration;
}

/// Time since korrid started the session.
pub struct MonotonicClock(Instant);

impl Default for MonotonicClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// A clock that moves only when told to.
#[derive(Clone, Default)]
pub struct ManualClock(Arc<Mutex<Duration>>);

impl ManualClock {
    pub fn advance(&self, by: Duration) {
        *self.0.lock().expect("clock poisoned") += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        *self.0.lock().expect("clock poisoned")
    }
}

/// The time of the last report, or of the start of play.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cadence {
    last: Option<Duration>,
}

impl Cadence {
    /// Play started or resumed: the next periodic report is `EVERY` later.
    pub fn started(&mut self, now: Duration) {
        self.last = Some(now);
    }

    /// A report went out now (pause, seek, end or a periodic one).
    pub fn reported(&mut self, now: Duration) {
        self.last = Some(now);
    }

    /// Whether a periodic report is due while playing.
    pub fn due(&self, now: Duration, playing: bool) -> bool {
        playing
            && self
                .last
                .is_some_and(|last| now.saturating_sub(last) >= EVERY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_periodic_report_is_due_every_30_seconds_of_play_only() {
        let mut cadence = Cadence::default();
        assert!(
            !cadence.due(Duration::from_secs(100), true),
            "nothing started"
        );
        cadence.started(Duration::from_secs(10));
        assert!(!cadence.due(Duration::from_secs(39), true));
        assert!(cadence.due(Duration::from_secs(40), true));
        assert!(!cadence.due(Duration::from_secs(40), false), "paused");
        cadence.reported(Duration::from_secs(40));
        assert!(!cadence.due(Duration::from_secs(69), true));
        assert!(cadence.due(Duration::from_secs(70), true));
    }
}
