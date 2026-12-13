//! Watching (ADR 0123): the device's one session of movies and episodes on
//! the main display, the sources it reads and reports to, the video player
//! it drives, the pictures it serves, and what it asks of the screen.

pub mod device;
mod model;
pub mod pictures;
pub mod plugin_source;
pub mod screen;
pub mod session;
pub mod source;
