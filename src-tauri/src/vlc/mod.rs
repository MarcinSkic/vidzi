//! The two ways to VLC: its HTTP interface (`client`, one window) and the pipe our script
//! `vlc/vidzi.lua` writes to (`pipe`, several windows). Both only receive data and turn it into
//! the same `PlayerPoll` with the parser in `models`; which of them counts is decided in
//! `scrobbler::tracker`.

pub mod client;
pub mod location;
pub mod models;
pub mod pipe;
