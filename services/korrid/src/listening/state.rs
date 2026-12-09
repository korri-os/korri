//! What korrid keeps of listening across a restart (ADR 0113, D): the
//! source, the queue, the current release and its position, paused, and
//! the two levels. State, not configuration: the person never edits it.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use super::queue::Queue;

pub const FILE: &str = "listening.json";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// The source plugin's listening source id. Absent while empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default)]
    pub queue: Queue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    #[serde(default)]
    pub position_seconds: f64,
    /// After a restart listening is always paused (ADR 0106); this records
    /// what it was, for the record's own completeness.
    #[serde(default = "paused")]
    pub paused: bool,
    #[serde(default)]
    pub levels: Levels,
}

fn paused() -> bool {
    true
}

/// Both levels, from 0 to 100.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Levels {
    pub media: f64,
    pub game: f64,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            media: 50.0,
            game: 100.0,
        }
    }
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            source_id: None,
            queue: Queue::default(),
            release_id: None,
            position_seconds: 0.0,
            paused: true,
            levels: Levels::default(),
        }
    }
}

impl Kept {
    /// The record as korrid starts with it: paused whatever it was, so
    /// listening never plays by itself after a restart.
    pub fn read(dir: &Path) -> Kept {
        let mut kept: Kept = fs::read(dir.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        kept.paused = true;
        kept.levels.media = kept.levels.media.clamp(0.0, 100.0);
        kept.levels.game = kept.levels.game.clamp(0.0, 100.0);
        kept
    }

    /// Write by rename, so a crash leaves the old record or the new one.
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        let path = dir.join(FILE);
        let temporary = dir.join(format!("{FILE}.new"));
        fs::write(
            &temporary,
            serde_json::to_vec_pretty(self).expect("kept serializes"),
        )?;
        fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_keeps_the_item_and_position_paused() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept {
            source_id: Some("ossicle".into()),
            queue: Queue {
                now: Some("e2".into()),
                up_next: vec!["e3".into()],
                handed_next: Some("e3".into()),
            },
            release_id: Some("e2-audio".into()),
            position_seconds: 612.0,
            paused: false,
            levels: Levels {
                media: 30.0,
                game: 80.0,
            },
        };
        kept.write(dir.path()).unwrap();
        let back = Kept::read(dir.path());
        assert!(back.paused);
        // What was handed to a player is not kept (ADR 0113 D).
        let record = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!record.contains("handed"), "{record}");
        assert_eq!(back.queue.handed_next, None);
        assert_eq!(back.queue.now, kept.queue.now);
        assert_eq!(back.queue.up_next, kept.queue.up_next);
        assert_eq!(back.position_seconds, 612.0);
        assert_eq!(back.levels, kept.levels);
    }

    #[test]
    fn no_record_or_a_broken_one_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Kept::read(dir.path()), Kept::default());
        fs::write(dir.path().join(FILE), b"{not json").unwrap();
        assert_eq!(Kept::read(dir.path()), Kept::default());
    }
}
