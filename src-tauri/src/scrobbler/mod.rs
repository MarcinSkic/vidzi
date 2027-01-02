//! Scrobbling: the pure state machine (`engine`) and its memory of the watched parts of a file
//! (`watched`), the tasks that poll the players (`sources`), one engine per player window with the
//! choice of what to show (`tracker`), the warnings about windows that are not tracked
//! (`untracked`), the queue that gets the scrobbles into the database (`write_queue`) and the
//! background task that drives it all (`service`).

pub mod engine;
pub mod service;
pub mod sources;
pub mod tracker;
pub mod untracked;
pub mod watched;
pub mod write_queue;
