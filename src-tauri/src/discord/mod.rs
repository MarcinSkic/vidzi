//! What is being watched, shown on Discord (#22). `presence` decides what may be shown, `episode`
//! finds the number of the episode, `preview` shows those numbers in the window, `state` holds what
//! the user chose and what plays, `progress` keeps the progress bar right, `client` talks to Discord
//! on its own thread. Nothing here is ever allowed to disturb the scrobbling.

pub mod client;
pub mod episode;
pub mod presence;
pub mod preview;
pub mod progress;
pub mod state;
