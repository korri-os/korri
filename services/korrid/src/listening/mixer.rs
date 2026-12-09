//! The two levels on PipeWire (ADR 0106, ADR 0112): the media level on the
//! player's stream, set when its node appears and before play; the game
//! level on the running game's streams. `Mixer` is the seam; the production
//! one is `pipewire::PipewireMixer`.

use futures::future::BoxFuture;

/// Which streams a level goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lookup {
    /// The streams found last time, while their unit runs on (a person
    /// moving a level). Found anew only when setting them fails.
    Remembered,
    /// Find them now: a new player, or a game that started or ended (its
    /// streams appear later, and node ids are reused).
    Anew,
}

pub trait Mixer: Send + Sync {
    /// Set `level` (0 to 100) on every output stream of `unit`. False when
    /// no stream of the unit appeared in time.
    fn set_unit(&self, unit: String, level: f64, lookup: Lookup) -> BoxFuture<'static, bool>;
    /// Set `level` on the running game's streams. Nothing when no game runs.
    fn set_game(&self, level: f64, lookup: Lookup) -> BoxFuture<'static, ()>;
}

/// A mixer for tests: it records every level it was asked to set.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct RecordingMixer {
    pub set: std::sync::Arc<std::sync::Mutex<Vec<(String, f64)>>>,
}

#[cfg(test)]
impl Mixer for RecordingMixer {
    fn set_unit(&self, unit: String, level: f64, _: Lookup) -> BoxFuture<'static, bool> {
        self.set.lock().unwrap().push((unit, level));
        Box::pin(async { true })
    }

    fn set_game(&self, level: f64, _: Lookup) -> BoxFuture<'static, ()> {
        self.set.lock().unwrap().push(("game".into(), level));
        Box::pin(async {})
    }
}
