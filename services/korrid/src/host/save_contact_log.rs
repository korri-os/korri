//! The journal line of a failed save contact with a peer. It names the peer
//! (its device key's first 12 hex digits and the name its endpoint record
//! carries) and the cause, so a refusal can be traced to one device and one
//! check. A peer that fails the same way every round (a device key with no
//! known address) writes its line once per [`REPEAT`], not once per round.
use crate::saves::peer::PeerSaveError;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// The least time between two identical lines for one peer.
pub(crate) const REPEAT: Duration = Duration::from_secs(6 * 60 * 60);
const KEY_PREFIX: usize = 12;

#[derive(Default)]
pub(crate) struct ContactLog {
    /// By device key: the last line written, when, and the identical lines
    /// held back since.
    last: HashMap<String, (String, Instant, u64)>,
}

impl ContactLog {
    /// The line to write for this failure, or None when the same line for
    /// this peer was written less than [`REPEAT`] ago.
    pub(crate) fn failed(
        &mut self,
        now: Instant,
        device: &str,
        name: Option<&str>,
        error: &PeerSaveError,
    ) -> Option<String> {
        let prefix = device.get(..KEY_PREFIX).unwrap_or(device);
        let peer = match name.filter(|name| !name.trim().is_empty()) {
            Some(name) => format!("{prefix} ({name})"),
            None => prefix.to_owned(),
        };
        let line = format!(
            "korrid save contact: {} peer {peer}: {error}",
            error.failure().code
        );
        match self.last.get_mut(device) {
            Some((last, at, held)) if *last == line && now.duration_since(*at) < REPEAT => {
                *held += 1;
                None
            }
            _ => {
                let held = self
                    .last
                    .insert(device.to_owned(), (line.clone(), now, 0))
                    .filter(|(last, _, _)| *last == line)
                    .map_or(0, |(_, _, held)| held);
                Some(match held {
                    0 => line,
                    held => format!("{line} ({held} more since the last such line)"),
                })
            }
        }
    }

    /// A contact that succeeded: its next failure is written at once.
    pub(crate) fn succeeded(&mut self, device: &str) {
        self.last.remove(device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn the_line_names_the_peer_and_the_cause() {
        let mut log = ContactLog::default();
        let error = PeerSaveError::Unauthorized(
            "the federation directory holds no owned device with this key".into(),
        );
        assert_eq!(
            log.failed(Instant::now(), KEY, Some("asama"), &error)
                .unwrap(),
            "korrid save contact: SavePeerUnauthorized peer 0123456789ab (asama): save peer is \
             not an authenticated device of this owner: the federation directory holds no \
             owned device with this key"
        );
        let other = "fe".repeat(32);
        assert_eq!(
            log.failed(
                Instant::now(),
                &other,
                None,
                &PeerSaveError::Network("x".into())
            )
            .unwrap(),
            "korrid save contact: SavePeerUnavailable peer fefefefefefe: save peer transport \
             is unavailable: x"
        );
    }

    #[test]
    fn a_peer_failing_the_same_way_each_round_writes_once_per_repeat() {
        let mut log = ContactLog::default();
        let error = PeerSaveError::Network("no connection and no remembered endpoint".into());
        let start = Instant::now();
        assert!(log.failed(start, KEY, None, &error).is_some());
        for round in 1..=20 {
            let at = start + Duration::from_secs(15 * 60 * round).min(REPEAT / 2);
            assert!(log.failed(at, KEY, None, &error).is_none());
        }
        let line = log.failed(start + REPEAT, KEY, None, &error).unwrap();
        assert!(
            line.ends_with("(20 more since the last such line)"),
            "{line}"
        );
        assert!(log.failed(start + REPEAT, KEY, None, &error).is_none());
    }

    #[test]
    fn a_new_cause_or_a_success_writes_at_once() {
        let mut log = ContactLog::default();
        let start = Instant::now();
        let network = PeerSaveError::Network("a".into());
        assert!(log.failed(start, KEY, None, &network).is_some());
        let refused = PeerSaveError::Unauthorized("b".into());
        assert!(log.failed(start, KEY, None, &refused).is_some());
        assert!(log.failed(start, KEY, None, &refused).is_none());
        log.succeeded(KEY);
        assert!(log.failed(start, KEY, None, &refused).is_some());
    }
}
