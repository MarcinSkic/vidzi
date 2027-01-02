//! What is being watched, shown on Discord (#22). `presence` decides what may be shown, `name_parts`
//! takes the file name apart, `template` puts the lines together, `preview` shows them in the window
//! before saving, `state` holds what the user chose and what plays, `progress` keeps the progress bar
//! right, `client` keeps the activity on Discord up to date, in a task of its own, and `pipe` carries
//! its messages. Nothing here is ever allowed to disturb the scrobbling.

pub mod client;
pub mod name_parts;
mod pipe;
pub mod presence;
pub mod preview;
pub mod progress;
pub mod state;
pub mod template;
