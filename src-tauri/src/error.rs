use serde::{Serialize, Serializer};

/// The one error type of the app. Each `#[from]` generates an `impl From<…> for AppError`,
/// which is what lets `?` convert e.g. a `rusqlite::Error` into `AppError::Db` automatically.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// An I/O error on a known file or directory — the message names it.
    #[error("cannot access {}: {source}", path.display())]
    File {
        path: std::path::PathBuf,
        source: std::io::Error,
    },

    /// `settings.json` exists but is not valid (D8): the app refuses to start rather than
    /// silently running with defaults (which could e.g. switch `dbPath` to an empty database).
    #[error("invalid settings file {}: {reason}", path.display())]
    InvalidSettings {
        path: std::path::PathBuf,
        reason: String,
    },

    /// A value from the window that the app would not start with.
    #[error("{0}")]
    InvalidSetting(String),

    /// This and the five below: a `dbPath` chosen in the window. Without the path, so that it cannot
    /// get into the log.
    #[error("this is not a full path of a file (such as D:\\Vidzi\\tracker.db)")]
    InvalidDbPath,

    #[error("this is a folder, the database has to be a file")]
    DbPathIsFolder,

    #[error("the folder of this file does not exist")]
    DbFolderNotFound,

    #[error("this file is not a Vidzi database")]
    NotVidziDatabase,

    #[error("this database comes from a newer version of Vidzi")]
    NewerSchema,

    /// Errors of the system about a file do not name it, so this has no path either.
    #[error("Vidzi cannot write to this file or folder: {0}")]
    DbPathNotWritable(std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("CSV error: {0}")]
    Csv(#[from] csv::Error),

    /// Patterns use the Rust `regex` syntax, which — unlike many regex engines — has no
    /// lookaround and no backreferences, so a pattern that works elsewhere can be rejected here.
    #[error("invalid regex (lookaround and backreferences are not supported): {0}")]
    Regex(#[from] regex::Error),

    /// A CSV row that parsed but holds a value we cannot use (bad date, negative count…).
    #[error("CSV import, row {row}: {message}")]
    CsvValue { row: u64, message: String },

    #[error("schema migration failed: {0}")]
    Migration(#[from] rusqlite_migration::Error),

    /// An update of a scrobble that has no row. Repeating it cannot help.
    #[error("no scrobble with id {0} in the database")]
    ScrobbleNotFound(String),

    /// Nothing left to edit or delete: the window showed rows that have changed since.
    #[error("these scrobbles are no longer in the database")]
    ScrobblesGone,

    #[error("the file name cannot be empty")]
    EmptyFileName,

    #[error("a file on Windows cannot have this name")]
    InvalidFileName,

    /// Without the path, so that it cannot get into the log.
    #[error("this is not a full path (such as F:\\Anime\\a.mkv) or an address (such as https://…)")]
    InvalidLocation,

    /// The database of VLC Tracker (the old version, EF Core) or a dev database from F1. The app
    /// does not read those (D6).
    #[error(
        "the database is in the old VLC Tracker format, which Vidzi does not read; point `dbPath` in settings.json at another file"
    )]
    LegacySchema,

    /// Shown in the window only: the path of a user must not get into the log.
    #[error(
        "cannot use the folder \"{0}\": it must be a full path (a drive such as F:\\Anime, or \\\\server\\share) without \".\" and \"..\", and no name in it may end with a space or a dot"
    )]
    InvalidDiscordFolder(String),

    #[error("this folder is no longer on the list")]
    DiscordFolderNotFound,

    /// Without the path, so that it cannot get into the log.
    #[error(
        "only a file inside one of the folders on the Discord list can have its own AniList entry"
    )]
    DiscordFileOutsideFolders,
    #[error(
        "the time after a pause must be from 0 to {} minutes",
        crate::db::discord::MAX_PAUSE_MINUTES
    )]
    InvalidPauseMinutes,

    #[error("the name pattern needs a group in round brackets around the number, e.g. \"E(\\d+)\"")]
    EpisodeRegexWithoutGroup,

    #[error(
        "a group in the name pattern cannot be called \"{0}\", templates use this name already"
    )]
    ReservedGroupName(String),

    #[error("the first line cannot be empty")]
    EmptyFirstLine,

    #[error("the template is too long")]
    TemplateTooLong,

    /// Shown in the window only, like the one below: both can quote the template.
    #[error("invalid template: {0}")]
    InvalidTemplate(String),

    #[error("unknown field \"{name}\"; available: {available}")]
    UnknownTemplateField { name: String, available: String },

    #[error(
        "this is not a link to an anime on AniList (it should look like https://anilist.co/anime/101633)"
    )]
    InvalidAnilistLink,

    #[error("there is no such anime on AniList")]
    AnilistNotFound,

    #[error("too many requests to AniList, try again in a minute")]
    AnilistTooManyRequests,

    #[error("cannot reach AniList")]
    AnilistUnreachable,

    #[error("unexpected answer from AniList")]
    AnilistUnexpectedAnswer,

    /// What the window wants to save, see `AnilistEntry::validated`.
    #[error(
        "invalid AniList entry: Discord needs a title of at least 2 characters, and the cover has to come from AniList"
    )]
    InvalidAnilistEntry,

    #[error(
        "Discord is off, but this could not be saved, so it may be on again after a restart: {0}"
    )]
    DiscordOffNotSaved(String),

    /// Building the HTTP client (for VLC or AniList) failed.
    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),

    /// Looking for an update, downloading it or checking its signature failed.
    #[error("update error: {0}")]
    Update(#[from] tauri_plugin_updater::Error),

    /// Resolving the app's directories (`app.path()`) failed.
    #[error("Tauri error: {0}")]
    Tauri(#[from] tauri::Error),

    /// A debug build started with the release identifier (D7 safety net).
    #[error(
        "debug build without the dev config (identifier \"{0}\") — run it with `pnpm tauri:dev`, which uses its own data directories"
    )]
    DevConfigMissing(String),
}

/// Tauri commands (F3) return `Result<T, AppError>`; Tauri needs the error to be `Serialize`
/// to send it to the frontend. We send just the message text.
impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
