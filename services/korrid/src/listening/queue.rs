//! The listening queue's rules (ADR 0106), as pure functions of the queue and
//! the podcast's episodes. No I/O: the session applies the result.

use serde::{Deserialize, Serialize};

/// One episode as the queue needs it: the facts the rules read.
#[derive(Clone, Debug, PartialEq)]
pub struct Episode {
    pub id: String,
    /// UTC epoch milliseconds; absent when the source has no date.
    pub published_at: Option<f64>,
    pub played: bool,
}

/// What listening holds: the item that plays or is paused, and what follows.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    #[serde(default)]
    pub up_next: Vec<String>,
    /// The item handed to the player as its next, which cannot be taken back
    /// (ADR 0112). Removing it from `up_next` makes korrid skip it on switch.
    /// Not kept (ADR 0113 D): a player started anew holds nothing handed.
    #[serde(skip)]
    pub handed_next: Option<String>,
}

/// Play replaces the queue: this episode, then the podcast's later unplayed
/// episodes, forward in time. After the newest, listening stops.
pub fn play(episodes: &[Episode], item: &str) -> Option<Queue> {
    let chosen = episodes.iter().find(|e| e.id == item)?;
    let mut later: Vec<&Episode> = episodes
        .iter()
        .filter(|e| e.id != item && !e.played && is_later(e, chosen))
        .collect();
    later.sort_by(|a, b| {
        a.published_at
            .partial_cmp(&b.published_at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Some(Queue {
        now: Some(item.to_owned()),
        up_next: later.into_iter().map(|e| e.id.clone()).collect(),
        handed_next: None,
    })
}

/// An undated episode follows no other: forward in time needs a date.
fn is_later(candidate: &Episode, chosen: &Episode) -> bool {
    match (candidate.published_at, chosen.published_at) {
        (Some(c), Some(n)) => c > n,
        _ => false,
    }
}

impl Queue {
    /// The item to hand the player as its next: the first of Up next.
    pub fn next_to_hand(&self) -> Option<&str> {
        self.up_next.first().map(String::as_str)
    }

    /// The player moved on to `id`. The item before it is done; `id` plays.
    /// Returns false when `id` was removed from Up next after it was handed,
    /// so the session skips it.
    pub fn switched(&mut self, id: &str) -> bool {
        self.handed_next = None;
        match self.up_next.iter().position(|i| i == id) {
            Some(at) => {
                self.up_next.drain(..=at);
                self.now = Some(id.to_owned());
                true
            }
            None => {
                self.now = Some(id.to_owned());
                false
            }
        }
    }

    /// The current item ended and nothing followed: start the next, or stop.
    pub fn ended(&mut self) -> Option<String> {
        self.handed_next = None;
        if self.up_next.is_empty() {
            self.now = None;
            return None;
        }
        let next = self.up_next.remove(0);
        self.now = Some(next.clone());
        Some(next)
    }

    /// Jump to an item of Up next; those before it are dropped.
    pub fn jump(&mut self, id: &str) -> bool {
        let Some(at) = self.up_next.iter().position(|i| i == id) else {
            return false;
        };
        self.up_next.drain(..=at);
        self.now = Some(id.to_owned());
        self.handed_next = None;
        true
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.up_next.len();
        self.up_next.retain(|i| i != id);
        before != self.up_next.len()
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_none()
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
