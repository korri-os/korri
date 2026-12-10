//! Listening (ADR 0106, ADR 0112, ADR 0113): the device's one session of
//! episodes, the queue's rules, what korrid keeps across a restart, the
//! player it drives, the sources it reads and reports to, and how korrid
//! finds the player's stream to set the media level.

pub mod device;
pub mod level;
pub mod library;
pub mod media;
pub mod mixer;
pub mod music;
mod music_report;
pub mod pipewire;
pub mod player;
pub mod plugin_source;
pub mod problem;
pub mod queue;
pub mod report;
pub mod session;
pub mod snapshot;
pub mod source;
pub mod state;
pub mod systemd_player;
