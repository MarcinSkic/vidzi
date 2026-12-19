//! What a player says in one poll, in a form common to all players. The scrobbler engine knows
//! only these types; each player's module (`vlc`, `mpv`) turns its own answers into them.

/// The outcome of one poll of a player — what the scrobbler engine reacts to.
/// They are separate variants because the engine treats them differently: some end the current
/// scrobble, others only change the status message.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerPoll {
    /// A file is loaded: playing, paused or stopped.
    Snapshot(PlayerSnapshot),
    /// The player answered, but nothing is loaded.
    NothingPlaying,
    /// The player refused the password.
    Unauthorized,
    /// No connection: the player is closed or its interface is off.
    Unreachable,
    /// Connected, but the player did not answer in time (e.g. busy seeking).
    TimedOut,
    /// The player answered, but is still opening a file, so there is no snapshot yet. Treated
    /// like `TimedOut`, as it also happens for a moment in the middle of a play.
    Loading,
    /// An answer we cannot use. The text says what was wrong (for the log).
    Malformed(String),
}

/// The loaded file and how it is being played.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSnapshot {
    /// The player's id of the playlist item. Changes on every track change, stays on loop and
    /// seek. `None` when the player did not give one.
    pub item_id: Option<i64>,
    /// Together with `item_id` tells whether this is still the same play. Separate from
    /// `file_name`, because the name of a stream may come late or change while it plays.
    pub key: String,
    /// The name the scrobble is stored under.
    pub file_name: String,
    pub title: Option<String>,
    /// The address as the player gives it; `media_source::recognise` cleans it. `None` when it is
    /// not known (yet).
    pub address: Option<String>,
    /// A live broadcast; `None` when the player does not say (yet).
    pub live: Option<bool>,
    /// Playback position as a fraction of the file, 0.0–1.0.
    pub position: f64,
    /// Length of the file in seconds, always above 0; `None` when unknown.
    pub length: Option<f64>,
    pub state: PlaybackState,
    /// The player repeats this one file.
    pub repeat: bool,
}

/// An enum, so the engine cannot misspell a state (B4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Playing,
    Paused,
    Stopped,
}
