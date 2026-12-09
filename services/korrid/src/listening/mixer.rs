//! The two levels on PipeWire (ADR 0106, ADR 0112): the media level on the
//! player's stream, set when its node appears and before play; the game
//! level on the running game's streams. `Mixer` is the seam; the production
//! one is `pipewire::PipewireMixer`.

use futures::future::BoxFuture;

pub trait Mixer: Send + Sync {
    /// Set `level` (0 to 100) on every output stream of `unit`. False when
    /// no stream of the unit appeared in time.
    fn set_unit(&self, unit: String, level: f64) -> BoxFuture<'static, bool>;
    /// Set `level` on the running game's streams. Nothing when no game runs.
    fn set_game(&self, level: f64) -> BoxFuture<'static, ()>;
}

/// A mixer for tests: it records every level it was asked to set.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct RecordingMixer {
    pub set: std::sync::Arc<std::sync::Mutex<Vec<(String, f64)>>>,
}

#[cfg(test)]
impl Mixer for RecordingMixer {
    fn set_unit(&self, unit: String, level: f64) -> BoxFuture<'static, bool> {
        self.set.lock().unwrap().push((unit, level));
        Box::pin(async { true })
    }

    fn set_game(&self, level: f64) -> BoxFuture<'static, ()> {
        self.set.lock().unwrap().push(("game".into(), level));
        Box::pin(async {})
    }
}
