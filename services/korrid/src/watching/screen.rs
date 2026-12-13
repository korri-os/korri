//! What watching needs from the rest of the device (ADR 0123, point 7 and
//! "While a movie plays"): the screen a game may hold, the player's window,
//! the shell's focus, the idle hold, and listening. The production side
//! lives with the host and listening; tests record what they are asked.

use futures::future::BoxFuture;

pub trait Screen: Send + Sync {
    /// A game holds the main display: it runs, starts, or waits under the
    /// shell. Watching does not start then.
    fn game_holds(&self) -> BoxFuture<'static, bool>;
    /// The player's window fills the main display, now and when it maps.
    /// With a companion display the shell's companion window keeps focus;
    /// on one display the movie takes it.
    fn show(&self) -> BoxFuture<'static, ()>;
    /// Watching ended: no window of the player is placed any more.
    fn hide(&self);
    /// Home on one display gives the shell the screen while watching
    /// holds it. False on a device with a companion display.
    fn one_display(&self) -> bool;
    /// Give the shell focus over the paused movie (Home on one display).
    fn shell(&self) -> BoxFuture<'static, ()>;
    /// Hold off the displays' idle power-off and the device's idle sleep
    /// while true.
    fn awake(&self, playing: bool);
}

/// Listening, as watching meets it: starting watching pauses it, and the
/// media level is its (ADR 0106, ADR 0123).
pub trait Listening: Send + Sync {
    fn pause(&self);
    /// The device's media level, 0 to 100.
    fn media_level(&self) -> f64;
}

/// A screen and a listening for tests: it records what watching asked.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct RecordingScreen {
    pub asked: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
    pub game: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub companion: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub awake: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(test)]
impl RecordingScreen {
    fn record(&self, what: &'static str) {
        self.asked.lock().unwrap().push(what);
    }

    pub fn asked(&self) -> Vec<&'static str> {
        self.asked.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl Screen for RecordingScreen {
    fn game_holds(&self) -> BoxFuture<'static, bool> {
        let game = self.game.load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move { game })
    }
    fn show(&self) -> BoxFuture<'static, ()> {
        self.record("show");
        Box::pin(async {})
    }
    fn hide(&self) {
        self.record("hide");
    }
    fn one_display(&self) -> bool {
        !self.companion.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn shell(&self) -> BoxFuture<'static, ()> {
        self.record("shell");
        Box::pin(async {})
    }
    fn awake(&self, playing: bool) {
        self.awake
            .store(playing, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
impl Listening for RecordingScreen {
    fn pause(&self) {
        self.record("pause listening");
    }
    fn media_level(&self) -> f64 {
        40.0
    }
}
