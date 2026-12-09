//! The player (ADR 0112): a program a plugin declares, run as a unit of the
//! runtime user, driven over one Unix socket korrid owns with the player
//! treaty (`korri-player-treaty`). `PlayerHost` starts and stops it; a
//! `Connection` carries commands to it and its events back to the session.

use futures::future::BoxFuture;
use korri_player_treaty::{Command, Event};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{unix::OwnedWriteHalf, UnixStream},
};

/// Why the player is not there.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerFailure(pub String);

/// Starts and stops the device's player.
pub struct StartedPlayer {
    pub stream: UnixStream,
    pub player_id: String,
}
impl StartedPlayer {
    pub fn trusted(&self) -> bool {
        matches!(
            self.player_id.split_once(':').map(|(ns, _)| ns),
            Some("@korri" | "@dev")
        )
    }
}

pub trait PlayerHost: Send + Sync {
    /// Start the player, paused, and return its one connection.
    fn start(&self) -> BoxFuture<'static, Result<StartedPlayer, PlayerFailure>>;
    /// Stop the player's unit. Nothing when none runs.
    fn stop(&self) -> BoxFuture<'static, ()>;
    /// The player's unit, whose cgroup names its PipeWire stream (ADR 0112).
    fn unit(&self) -> String;
}

/// What the reader task tells the session.
#[derive(Debug)]
pub enum Heard {
    Event(Event),
    /// The connection ended: the player exits with it (ADR 0113, build).
    Closed,
}

/// The session's end of one player connection.
pub struct Connection {
    writer: OwnedWriteHalf,
}

impl Connection {
    /// Split the stream; every event and the close go to `heard`.
    pub fn open(stream: UnixStream, heard: impl Fn(Heard) + Send + 'static) -> Self {
        let (reader, writer) = stream.into_split();
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) => match korri_player_treaty::decode::<Event>(&line) {
                        Ok(event) => heard(Heard::Event(event)),
                        // One bad line is the player's fault, not the end.
                        Err(_) => eprintln!("korrid listening: invalid player event"),
                    },
                    Ok(None) | Err(_) => {
                        heard(Heard::Closed);
                        return;
                    }
                }
            }
        });
        Self { writer }
    }

    /// Send one command. An error means the connection is gone; the reader
    /// reports it as `Closed`.
    pub async fn send(&mut self, command: &Command) -> bool {
        let line = korri_player_treaty::encode(command);
        self.writer.write_all(line.as_bytes()).await.is_ok()
    }
}

/// A player host for tests: each start makes a socket pair and hands the
/// player's end to the test, which plays the player.
#[cfg(test)]
pub struct PairedPlayer {
    pub player_id: String,
    pub ends: tokio::sync::mpsc::UnboundedSender<UnixStream>,
    pub stops: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// When set, `start` fails, as a player that cannot run.
    pub refuse: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(test)]
impl PlayerHost for PairedPlayer {
    fn start(&self) -> BoxFuture<'static, Result<StartedPlayer, PlayerFailure>> {
        let ends = self.ends.clone();
        let player_id = self.player_id.clone();
        let refuse = self.refuse.load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            if refuse {
                return Err(PlayerFailure("refused".into()));
            }
            let (ours, theirs) = UnixStream::pair().map_err(|e| PlayerFailure(e.to_string()))?;
            ends.send(theirs)
                .map_err(|_| PlayerFailure("no test player".into()))?;
            Ok(StartedPlayer {
                stream: ours,
                player_id,
            })
        })
    }

    fn stop(&self) -> BoxFuture<'static, ()> {
        self.stops.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async {})
    }

    fn unit(&self) -> String {
        "korri-listening-player.service".into()
    }
}
