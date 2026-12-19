//! mpv's JSON IPC: one named pipe per window, opened by the script `vidzi-ipc.lua`. The client
//! asks for mpv's properties, the models turn them into a `PlayerPoll`.

pub mod client;
pub mod item;
pub mod models;
pub mod script_check;
