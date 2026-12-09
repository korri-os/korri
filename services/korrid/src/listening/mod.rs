//! Listening (ADR 0106, ADR 0112, ADR 0113): the device's one session of
//! episodes, the queue's rules, what korrid keeps across a restart, and how
//! korrid finds the player's stream to set the music level.

pub mod level;
pub mod queue;
pub mod state;
