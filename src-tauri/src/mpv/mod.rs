//! mpv's JSON IPC: a named pipe, one per window with the script `vidzi-ipc.lua`, otherwise only
//! for the first window. The client asks for mpv's properties, the models turn them into a
//! `PlayerPoll`.

pub mod client;
pub mod item;
pub mod models;
