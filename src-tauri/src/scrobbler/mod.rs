//! Scrobbling: the pure state machine (`engine`), the queue that gets its scrobbles into the
//! database (`write_queue`) and the background task that drives both (`service`).

pub mod engine;
pub mod service;
pub mod write_queue;
