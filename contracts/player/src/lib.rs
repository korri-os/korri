//! The player treaty (ADR 0112): how korrid drives a player that a plugin
//! declares, and what the player tells korrid.
//!
//! Line-delimited JSON over a Unix socket that korrid owns. Every message is
//! taken from the player spike (`docs/briefs/2026-12-08-listening-slice-1-contract.md`,
//! proposal A). Events arrive late relative to commands, so each names its item.
use serde::{Deserialize, Serialize};

/// Transport budget, not a stored schema. A longer line is refused.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;

/// korrid to the player. Tagged `cmd`, as the spike's are.
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Play this item next, replacing what plays. The player stays paused
    /// until `Play`.
    LoadCurrent {
        id: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        headers: Option<std::collections::BTreeMap<String, String>>,
    },
    /// The item after the current one, for a seam without a gap. Once sent it
    /// cannot be taken back: korrid skips it on `Switched` instead.
    LoadNext {
        id: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        headers: Option<std::collections::BTreeMap<String, String>>,
    },
    Play,
    Pause,
    /// An absolute position in the current item, in seconds.
    Seek { pos: f64 },
    Quit,
}

// Commands can hold a private bearer. Never format their fields for diagnostics.
impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::LoadCurrent { .. } => "LoadCurrent",
            Self::LoadNext { .. } => "LoadNext",
            Self::Play => "Play", Self::Pause => "Pause", Self::Seek { .. } => "Seek", Self::Quit => "Quit",
        })
    }
}

/// The player to korrid. Tagged `event`, as the spike's are.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Loaded {
        id: String,
        /// Seconds. Absent when the player cannot tell yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dur: Option<f64>,
        seekable: bool,
    },
    /// Sound for this item reached the output.
    Started { id: String },
    /// About once a second while playing. Seconds.
    Position {
        id: String,
        pos: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dur: Option<f64>,
    },
    /// The next item took over from `from`, heard at this moment.
    Switched { from: String, id: String, gapless: bool },
    /// The item ended and nothing followed it.
    Ended { id: String },
    /// `id` names the item that failed, current or next; absent for a fault
    /// in the protocol itself.
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        kind: String,
        message: String,
    },
    Buffering { percent: u8 },
}

/// One message as one line, with its newline.
pub fn encode<T: Serialize>(message: &T) -> String {
    let mut line = serde_json::to_string(message).expect("treaty types always serialize");
    line.push('\n');
    line
}

#[derive(Debug, PartialEq)]
pub enum DecodeError {
    TooLong,
    Invalid(String),
}

/// One line, without its newline, into a message.
pub fn decode<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, DecodeError> {
    if line.len() > MAX_MESSAGE_BYTES {
        return Err(DecodeError::TooLong);
    }
    serde_json::from_str(line).map_err(|e| DecodeError::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests;
