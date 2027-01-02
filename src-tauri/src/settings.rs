//! `settings.json`: reading it at start-up, changing it from the window (#12), and the settings in
//! use. Every change is sent to the window as the `settings-changed` event.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use log::LevelFilter;
use rusqlite::ToSql;
use rusqlite::types::{FromSql, FromSqlResult, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::db;
use crate::discord::presence::is_same_path;
use crate::error::AppError;
use crate::media_source::unknown_value;
use crate::scrobbler::service::ScrobblerHandle;
use crate::status::StatusState;

/// Name of the Tauri event carrying a [`SettingsView`], sent after a change was saved.
const SETTINGS_CHANGED_EVENT: &str = "settings-changed";

/// `settings.json` in `app_config_dir()` (D8). Each key also has its variant in
/// [`SettingsChange`].
///
/// `#[serde(default)]` on the struct means: a key missing from the file takes its value
/// from `Settings::default()` below.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Another database file instead of `app_local_data_dir()\tracker.db`.
    pub db_path: Option<PathBuf>,
    /// Share of the file (0–1] that must be played before it counts as a scrobble.
    pub percentage_required_to_scrobble: f64,
    /// Minutes of a live broadcast (> 0) that must be played before it counts as a scrobble: it
    /// has no length to take a share of.
    pub live_minutes_required_to_scrobble: f64,
    pub vlc_password: Password,
    /// Store when a file was played (`played_at`); off = `NULL`.
    pub save_date: bool,
    pub vlc_port: u16,
    /// Whether to ask the windows of this player what they play.
    pub track_vlc: bool,
    pub track_mpv: bool,
    /// Which picture the lists show when a file has both. A folder can have its own choice.
    pub thumbnail_source: ThumbnailSource,
    pub log_level: LogLevel,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            db_path: None,
            percentage_required_to_scrobble: 0.7,
            live_minutes_required_to_scrobble: 10.0,
            vlc_password: Password("password".to_string()),
            save_date: true,
            vlc_port: 9080,
            track_vlc: true,
            track_mpv: true,
            thumbnail_source: ThumbnailSource::Cover,
            log_level: LogLevel::Warn,
        }
    }
}

impl Settings {
    /// `dbPath` with an empty string treated as "not set".
    pub fn db_path(&self) -> Option<&Path> {
        self.db_path
            .as_deref()
            .filter(|path| !path.as_os_str().is_empty())
    }
}

/// The password of VLC. A type of its own, so that printing the settings with `{:?}` cannot put it
/// in a log, and neither can the error about a value that is not text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Value")]
pub struct Password(pub String);

impl fmt::Debug for Password {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("Password(hidden)")
    }
}

impl TryFrom<Value> for Password {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, String> {
        match value {
            Value::String(text) => Ok(Password(text)),
            // serde's own message would quote the value, e.g. a password of digits only
            _ => Err("vlcPassword must be text in quotation marks".to_string()),
        }
    }
}

/// The picture of a file in the lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThumbnailSource {
    /// The cover of its AniList entry.
    Cover,
    /// The thumbnail that Windows makes of it.
    File,
}

impl ThumbnailSource {
    fn as_str(self) -> &'static str {
        match self {
            ThumbnailSource::Cover => "cover",
            ThumbnailSource::File => "file",
        }
    }
}

// A folder can have its own choice, which is in the database (`discord_folders`).

impl ToSql for ThumbnailSource {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str()))
    }
}

impl FromSql for ThumbnailSource {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "cover" => Ok(ThumbnailSource::Cover),
            "file" => Ok(ThumbnailSource::File),
            other => Err(unknown_value("thumbnail_source", other)),
        }
    }
}

/// Log level with the `log` crate's names. Written in lowercase; read case-insensitively
/// (`"Warn"` works too) through `TryFrom<String>` below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum LogLevel {
    Off,
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl TryFrom<String> for LogLevel {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "off" => Ok(LogLevel::Off),
            "error" => Ok(LogLevel::Error),
            "warn" => Ok(LogLevel::Warn),
            "info" => Ok(LogLevel::Info),
            "debug" => Ok(LogLevel::Debug),
            "trace" => Ok(LogLevel::Trace),
            _ => Err(format!(
                "unknown logLevel \"{value}\" (use off, error, warn, info, debug or trace)"
            )),
        }
    }
}

impl LogLevel {
    pub fn to_level_filter(self) -> LevelFilter {
        match self {
            LogLevel::Off => LevelFilter::Off,
            LogLevel::Error => LevelFilter::Error,
            LogLevel::Warn => LevelFilter::Warn,
            LogLevel::Info => LevelFilter::Info,
            LogLevel::Debug => LevelFilter::Debug,
            LogLevel::Trace => LevelFilter::Trace,
        }
    }
}

/// What the file looks like on disk: the known settings plus whatever else is in it.
/// With `flatten`, serde fills `settings` from the keys it knows and puts every remaining
/// key into `unknown` — that is how we notice typos without rejecting the file.
#[derive(Deserialize)]
struct SettingsFile {
    #[serde(flatten)]
    settings: Settings,
    #[serde(flatten)]
    unknown: BTreeMap<String, serde_json::Value>,
}

/// Settings plus warnings about unknown keys (typos). They are shown with the status; those from the
/// start-up are also logged.
#[derive(Debug, Clone)]
pub struct LoadedSettings {
    pub settings: Settings,
    pub warnings: Vec<String>,
}

/// Reads the settings file. Missing file → writes the defaults and uses them.
/// Invalid file (syntax, type, unknown value, out of range) → `AppError::InvalidSettings`,
/// and the app refuses to start (D8); an existing file is not touched here.
pub fn load(path: &Path) -> Result<LoadedSettings, AppError> {
    // `|source| …` builds the error only when there is one; `path` is borrowed into it.
    let file_error = |source| AppError::File {
        path: path.to_path_buf(),
        source,
    };

    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let settings = Settings::default();
            std::fs::write(path, serde_json::to_string_pretty(&settings)?).map_err(file_error)?;
            return Ok(LoadedSettings {
                settings,
                warnings: Vec::new(),
            });
        }
        Err(error) => return Err(file_error(error)),
    };

    parse(&text).map_err(|reason| AppError::InvalidSettings {
        path: path.to_path_buf(),
        reason,
    })
}

/// One change made in the window. In JSON it is an object with a single key, the same as in the
/// file: `{ "vlcPort": 9080 }`. Only one key at a time, so two quick changes cannot undo each other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsChange {
    /// `None` (`null`) or an empty path = the default file.
    DbPath(Option<PathBuf>),
    PercentageRequiredToScrobble(f64),
    LiveMinutesRequiredToScrobble(f64),
    VlcPassword(Password),
    SaveDate(bool),
    VlcPort(u16),
    TrackVlc(bool),
    TrackMpv(bool),
    ThumbnailSource(ThumbnailSource),
    LogLevel(LogLevel),
}

/// Changes one key of the settings file and returns everything that is in it now.
///
/// The file is read again, so what the user has changed in it by hand stays, unknown keys too. A
/// file that is invalid already is an error and is left as it was. A missing one starts from the
/// defaults.
pub fn save(path: &Path, change: SettingsChange) -> Result<LoadedSettings, AppError> {
    let file_error = |source| AppError::File {
        path: path.to_path_buf(),
        source,
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            serde_json::to_string(&Settings::default())?
        }
        Err(error) => return Err(file_error(error)),
    };
    // Before the change, which could otherwise replace the very value that is wrong.
    parse(&text).map_err(|reason| AppError::InvalidSettings {
        path: path.to_path_buf(),
        reason,
    })?;

    let change = match change {
        SettingsChange::DbPath(Some(db_path)) if db_path.as_os_str().is_empty() => {
            SettingsChange::DbPath(None)
        }
        SettingsChange::DbPath(Some(db_path)) => {
            SettingsChange::DbPath(Some(db::check_new_path(&db_path)?))
        }
        other => other,
    };

    // As plain JSON, not as `Settings`, which would lose the unknown keys.
    let mut file: Map<String, Value> = serde_json::from_str(&text)?;
    // The change is an object with one key, so this replaces or adds exactly that key.
    let changed: Map<String, Value> = serde_json::from_value(serde_json::to_value(&change)?)?;
    file.extend(changed);

    let text = serde_json::to_string_pretty(&file)?;
    let loaded = parse(&text).map_err(AppError::InvalidSetting)?;
    replace_file(path, &text).map_err(file_error)?;
    Ok(loaded)
}

/// Writes under another name first, so that `settings.json` is always whole: either the old or the
/// new one, also when the computer loses power in the middle.
fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let result = write_to_disk(&temporary, text).and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        // It has the password in it. The error worth reporting is the first one.
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn write_to_disk(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(text.as_bytes())?;
    // Windows may otherwise do the renaming before the content is on the disk.
    file.sync_all()
}

/// Parses the file content and checks the values. `Err` carries the reason (serde's
/// message includes line and column).
fn parse(text: &str) -> Result<LoadedSettings, String> {
    let file: SettingsFile = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let settings = file.settings;

    let percentage = settings.percentage_required_to_scrobble;
    if !(percentage > 0.0 && percentage <= 1.0) {
        return Err(format!(
            "percentageRequiredToScrobble must be above 0 and at most 1, got {percentage}"
        ));
    }
    let live_minutes = settings.live_minutes_required_to_scrobble;
    if !(live_minutes > 0.0 && live_minutes.is_finite()) {
        return Err(format!(
            "liveMinutesRequiredToScrobble must be above 0, got {live_minutes}"
        ));
    }
    if settings.vlc_port == 0 {
        return Err("vlcPort must not be 0".to_string());
    }

    let warnings = file
        .unknown
        .keys()
        .map(|key| format!("Unknown key \"{key}\" in settings.json is ignored"))
        .collect();
    Ok(LoadedSettings { settings, warnings })
}

/// What the window gets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    /// `flatten` puts the keys of the settings next to the ones below, without a level in between.
    #[serde(flatten)]
    pub settings: Settings,
    /// The database opened at start-up, used until the app ends.
    pub active_db_path: PathBuf,
    /// The one used without `dbPath`.
    pub default_db_path: PathBuf,
    /// The settings point at another database than the one in use.
    pub is_restart_needed: bool,
}

/// The settings in use, managed as Tauri state.
pub struct SettingsState {
    file: PathBuf,
    active_db_path: PathBuf,
    default_db_path: PathBuf,
    settings: Mutex<Settings>,
    /// Held for a whole save, event included, so that saves go one after another. Apart from the lock
    /// on `settings`, so that reading those never waits for the disk.
    saving: Mutex<()>,
}

impl SettingsState {
    pub fn new(
        file: PathBuf,
        settings: Settings,
        active_db_path: PathBuf,
        default_db_path: PathBuf,
    ) -> Self {
        Self {
            file,
            active_db_path,
            default_db_path,
            settings: Mutex::new(settings),
            saving: Mutex::new(()),
        }
    }

    pub fn active_db_path(&self) -> &Path {
        &self.active_db_path
    }

    /// A copy of what is in use (`get_settings`).
    pub fn snapshot(&self) -> SettingsView {
        let settings = self.lock().clone();
        let chosen = db::db_path(&settings, &self.default_db_path);
        // Equal also covers a relative path written by hand, which `is_same_path` does not accept.
        let is_active = chosen == self.active_db_path
            || is_same_path(
                &chosen.to_string_lossy(),
                &self.active_db_path.to_string_lossy(),
            );
        SettingsView {
            settings,
            active_db_path: self.active_db_path.clone(),
            default_db_path: self.default_db_path.clone(),
            is_restart_needed: !is_active,
        }
    }

    /// For the pictures in the lists, which are asked for one by one.
    pub fn thumbnail_source(&self) -> ThumbnailSource {
        self.lock().thumbnail_source
    }

    /// Blocks on the disk, so never on the main thread.
    fn save(&self, app: &AppHandle, change: SettingsChange) -> Result<(), AppError> {
        let _guard = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let loaded = self.store(change)?;
        // No other save can get in between, so what runs always ends up with the newest settings.
        // `dbPath` waits for the next start, and the pictures look into this state by themselves.
        log::set_max_level(loaded.settings.log_level.to_level_filter());
        // Before the scrobbler, whose next round sends the status out.
        app.state::<StatusState>().set_settings(
            loaded.warnings,
            loaded.settings.percentage_required_to_scrobble,
        );
        app.state::<ScrobblerHandle>().apply(loaded.settings);
        if let Err(error) = app.emit(SETTINGS_CHANGED_EVENT, self.snapshot()) {
            log::warn!("Cannot emit {SETTINGS_CHANGED_EVENT}: {error}");
        }
        Ok(())
    }

    /// First in the file, then in memory. After an error both stay as they were.
    fn store(&self, change: SettingsChange) -> Result<LoadedSettings, AppError> {
        let loaded = save(&self.file, change)?;
        *self.lock() = loaded.settings.clone();
        Ok(loaded)
    }

    /// Plain data replaced as a whole, so a poisoned mutex is still safe to use.
    fn lock(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Saves one change made in the window and tells the window about it.
pub async fn save_change(app: &AppHandle, change: SettingsChange) -> Result<(), AppError> {
    let app = app.clone();
    // `move` gives the closure its own `app` and `change`, because it runs on another thread.
    tauri::async_runtime::spawn_blocking(move || app.state::<SettingsState>().save(&app, change))
        .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn password(text: &str) -> Password {
        Password(text.to_string())
    }

    #[test]
    fn missing_keys_take_defaults() {
        let loaded = parse(r#"{ "vlcPassword": "secret" }"#).unwrap();
        assert_eq!(loaded.settings.vlc_password, password("secret"));
        assert_eq!(loaded.settings.percentage_required_to_scrobble, 0.7);
        assert_eq!(loaded.settings.live_minutes_required_to_scrobble, 10.0);
        assert_eq!(loaded.settings.vlc_port, 9080);
        assert!(loaded.settings.track_vlc && loaded.settings.track_mpv);
        assert_eq!(loaded.settings.thumbnail_source, ThumbnailSource::Cover);
        assert_eq!(loaded.settings.log_level, LogLevel::Warn);
        assert_eq!(loaded.settings.db_path, None);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn reads_every_key() {
        let json = r#"{"dbPath":"D:\\data\\tracker.db","percentageRequiredToScrobble":0.5,
            "liveMinutesRequiredToScrobble":2.5,
            "vlcPassword":"p","saveDate":false,"vlcPort":8080,"logLevel":"info",
            "trackVlc":false,"trackMpv":false,"thumbnailSource":"file"}"#;
        let loaded = parse(json).unwrap();
        let settings = loaded.settings;
        assert_eq!(settings.db_path(), Some(Path::new(r"D:\data\tracker.db")));
        assert_eq!(settings.percentage_required_to_scrobble, 0.5);
        assert_eq!(settings.live_minutes_required_to_scrobble, 2.5);
        assert_eq!(settings.vlc_password, password("p"));
        assert!(!settings.save_date);
        assert_eq!(settings.vlc_port, 8080);
        assert_eq!(settings.log_level, LogLevel::Info);
        assert!(!settings.track_vlc && !settings.track_mpv);
        assert_eq!(settings.thumbnail_source, ThumbnailSource::File);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn vlc_port_must_be_a_number() {
        assert!(parse(r#"{ "vlcPort": "9080" }"#).is_err());
        assert!(parse(r#"{ "vlcPort": 70000 }"#).is_err());
    }

    #[test]
    fn vlc_port_zero_is_an_error() {
        let reason = parse(r#"{ "vlcPort": 0 }"#).unwrap_err();
        assert!(reason.contains("vlcPort"), "{reason}");
    }

    #[test]
    fn unknown_keys_are_reported_but_do_not_reject_the_file() {
        let loaded =
            parse(r#"{ "serverPort": "9518", "vlcPasword": "typo", "saveDate": false }"#).unwrap();
        assert!(!loaded.settings.save_date);
        assert_eq!(
            loaded.warnings,
            [
                "Unknown key \"serverPort\" in settings.json is ignored",
                "Unknown key \"vlcPasword\" in settings.json is ignored"
            ]
        );
    }

    #[test]
    fn percentage_out_of_range_is_an_error() {
        for value in ["0", "-0.5", "1.5"] {
            let reason =
                parse(&format!(r#"{{ "percentageRequiredToScrobble": {value} }}"#)).unwrap_err();
            assert!(
                reason.contains("percentageRequiredToScrobble"),
                "{value}: {reason}"
            );
        }
        let loaded = parse(r#"{ "percentageRequiredToScrobble": 1 }"#).unwrap();
        assert_eq!(loaded.settings.percentage_required_to_scrobble, 1.0);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn live_minutes_must_be_a_number_above_zero() {
        for value in ["0", "-1", "-0.5"] {
            let reason = parse(&format!(
                r#"{{ "liveMinutesRequiredToScrobble": {value} }}"#
            ))
            .unwrap_err();
            assert!(
                reason.contains("liveMinutesRequiredToScrobble"),
                "{value}: {reason}"
            );
        }
        // 1e999 is more than an f64 can hold
        for value in [r#""10""#, "null", "1e999"] {
            assert!(
                parse(&format!(
                    r#"{{ "liveMinutesRequiredToScrobble": {value} }}"#
                ))
                .is_err(),
                "{value}"
            );
        }
        let loaded = parse(r#"{ "liveMinutesRequiredToScrobble": 1 }"#).unwrap();
        assert_eq!(loaded.settings.live_minutes_required_to_scrobble, 1.0);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn log_level_uses_rust_names_case_insensitively() {
        for (name, level) in [
            ("off", LogLevel::Off),
            ("error", LogLevel::Error),
            ("Warn", LogLevel::Warn),
            ("INFO", LogLevel::Info),
            ("debug", LogLevel::Debug),
            ("trace", LogLevel::Trace),
        ] {
            let loaded = parse(&format!(r#"{{ "logLevel": "{name}" }}"#)).unwrap();
            assert_eq!(loaded.settings.log_level, level, "{name}");
        }
    }

    /// Level names of other logging systems are refused, not guessed.
    #[test]
    fn foreign_log_level_names_are_rejected() {
        for name in ["warning", "information", "critical", "none"] {
            assert!(
                parse(&format!(r#"{{ "logLevel": "{name}" }}"#)).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn empty_db_path_counts_as_unset() {
        let loaded = parse(r#"{ "dbPath": "" }"#).unwrap();
        assert_eq!(loaded.settings.db_path(), None);
    }

    #[test]
    fn log_levels_map_onto_log_crate() {
        assert_eq!(LogLevel::Off.to_level_filter(), LevelFilter::Off);
        assert_eq!(LogLevel::Warn.to_level_filter(), LevelFilter::Warn);
        assert_eq!(LogLevel::Trace.to_level_filter(), LevelFilter::Trace);
    }

    #[test]
    fn load_writes_defaults_when_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warnings.is_empty());

        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            written,
            serde_json::json!({
                "dbPath": null,
                "percentageRequiredToScrobble": 0.7,
                "liveMinutesRequiredToScrobble": 10.0,
                "vlcPassword": "password",
                "saveDate": true,
                "vlcPort": 9080,
                "trackVlc": true,
                "trackMpv": true,
                "thumbnailSource": "cover",
                "logLevel": "warn"
            })
        );
        // the written file reads back as the defaults, without warnings
        let again = load(&path).unwrap();
        assert_eq!(again.settings, Settings::default());
        assert!(again.warnings.is_empty());
    }

    /// Every kind of invalid file is refused with the path and the reason, and left as it was.
    #[test]
    fn load_refuses_an_invalid_file_and_leaves_it_alone() {
        let cases = [
            ("syntax", "{ not json", "line 1 column 3"),
            // with `flatten` serde cannot name the field, but line and column point at it
            (
                "wrong type",
                r#"{ "vlcPort": "9080" }"#,
                "expected u16 at line 1 column 21",
            ),
            (
                "unknown log level",
                r#"{ "logLevel": "warning" }"#,
                "unknown logLevel",
            ),
            (
                "out of range",
                r#"{ "percentageRequiredToScrobble": 2 }"#,
                "at most 1",
            ),
            ("port 0", r#"{ "vlcPort": 0 }"#, "vlcPort"),
            (
                "unknown picture",
                r#"{ "thumbnailSource": "Cover" }"#,
                "expected `cover` or `file`",
            ),
            (
                "no live minutes",
                r#"{ "liveMinutesRequiredToScrobble": 0 }"#,
                "liveMinutesRequiredToScrobble",
            ),
        ];
        for (name, content, expected) in cases {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            std::fs::write(&path, content).unwrap();

            let error = load(&path).unwrap_err();
            let AppError::InvalidSettings {
                path: error_path,
                reason,
            } = &error
            else {
                panic!("{name}: expected InvalidSettings, got {error}");
            };
            assert_eq!(error_path, &path, "{name}");
            assert!(reason.contains(expected), "{name}: {reason}");
            assert!(
                error.to_string().contains("settings.json"),
                "{name}: {error}"
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), content, "{name}");
        }
    }

    #[test]
    fn load_reads_an_existing_file_without_rewriting_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let content = r#"{"vlcPassword":"x","vlcPort":1234}"#;
        std::fs::write(&path, content).unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!(loaded.settings.vlc_password, password("x"));
        assert_eq!(loaded.settings.vlc_port, 1234);
        // a file from before this key existed: the default, without a warning
        assert_eq!(loaded.settings.live_minutes_required_to_scrobble, 10.0);
        assert!(loaded.warnings.is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }

    #[test]
    fn the_password_is_never_printed() {
        let settings = Settings {
            vlc_password: password("hunter2"),
            ..Settings::default()
        };
        let change = SettingsChange::VlcPassword(password("hunter2"));
        let view = state(Path::new("settings.json"), settings.clone()).snapshot();
        for printed in [
            format!("{settings:?}"),
            format!("{change:?}"),
            format!("{view:?}"),
        ] {
            assert!(!printed.contains("hunter2"), "{printed}");
        }
        // the quotation marks are easy to forget around digits
        let reason = parse(r#"{ "vlcPassword": 987654 }"#).unwrap_err();
        assert!(reason.contains("vlcPassword"), "{reason}");
        assert!(!reason.contains("987654"), "{reason}");
    }

    /// The contract with the window. Each change is also the key and the value for the file.
    #[test]
    fn a_change_is_one_key_in_json() {
        let cases = [
            (SettingsChange::DbPath(None), json!({ "dbPath": null })),
            (
                SettingsChange::DbPath(Some(PathBuf::from(r"D:\a.db"))),
                json!({ "dbPath": r"D:\a.db" }),
            ),
            (
                SettingsChange::PercentageRequiredToScrobble(0.5),
                json!({ "percentageRequiredToScrobble": 0.5 }),
            ),
            (
                SettingsChange::LiveMinutesRequiredToScrobble(2.5),
                json!({ "liveMinutesRequiredToScrobble": 2.5 }),
            ),
            (
                SettingsChange::VlcPassword(password("p")),
                json!({ "vlcPassword": "p" }),
            ),
            (
                SettingsChange::SaveDate(false),
                json!({ "saveDate": false }),
            ),
            (SettingsChange::VlcPort(8080), json!({ "vlcPort": 8080 })),
            (
                SettingsChange::TrackVlc(false),
                json!({ "trackVlc": false }),
            ),
            (
                SettingsChange::TrackMpv(false),
                json!({ "trackMpv": false }),
            ),
            (
                SettingsChange::ThumbnailSource(ThumbnailSource::File),
                json!({ "thumbnailSource": "file" }),
            ),
            (
                SettingsChange::LogLevel(LogLevel::Debug),
                json!({ "logLevel": "debug" }),
            ),
        ];
        let mut changed_keys = std::collections::BTreeSet::new();
        for (change, expected) in cases {
            assert_eq!(serde_json::to_value(&change).unwrap(), expected);
            changed_keys.extend(expected.as_object().unwrap().keys().cloned());
            let read: SettingsChange = serde_json::from_value(expected).unwrap();
            assert_eq!(read, change);
        }
        // every key of the file can be changed
        let all = serde_json::to_value(Settings::default()).unwrap();
        assert!(all.as_object().unwrap().keys().eq(&changed_keys));

        // whole numbers, as JavaScript writes 1.0
        let read: SettingsChange =
            serde_json::from_str(r#"{ "percentageRequiredToScrobble": 1 }"#).unwrap();
        assert_eq!(read, SettingsChange::PercentageRequiredToScrobble(1.0));
        for json in [r#"{ "other": 1 }"#, r#"{ "vlcPort": 1, "saveDate": true }"#] {
            assert!(serde_json::from_str::<SettingsChange>(json).is_err());
        }
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn files_in(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn save_changes_only_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // "INFO" is how the user wrote it, so it stays too
        let content = r#"{"vlcPort":1234,"logLevel":"INFO","vlcPasword":"typo",
            "mine":{"z":[1,2.5,null],"a":"Żółć"}}"#;
        std::fs::write(&path, content).unwrap();

        let loaded = save(&path, SettingsChange::TrackMpv(false)).unwrap();
        assert!(!loaded.settings.track_mpv);
        assert_eq!(loaded.settings.vlc_port, 1234);
        assert_eq!(loaded.warnings.len(), 2);
        assert_eq!(
            read_json(&path),
            json!({
                "vlcPort": 1234,
                "logLevel": "INFO",
                "vlcPasword": "typo",
                "mine": { "z": [1, 2.5, null], "a": "Żółć" },
                "trackMpv": false
            })
        );
        assert_eq!(load(&path).unwrap().settings, loaded.settings);
        // nothing else is left behind
        assert_eq!(files_in(dir.path()), ["settings.json"]);
    }

    #[test]
    fn save_refuses_wrong_values_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let content = r#"{"vlcPort":1234}"#;
        std::fs::write(&path, content).unwrap();

        for change in [
            SettingsChange::PercentageRequiredToScrobble(0.0),
            SettingsChange::PercentageRequiredToScrobble(1.01),
            SettingsChange::LiveMinutesRequiredToScrobble(0.0),
            SettingsChange::LiveMinutesRequiredToScrobble(-1.0),
            SettingsChange::VlcPort(0),
        ] {
            let error = save(&path, change.clone()).unwrap_err();
            assert!(
                matches!(error, AppError::InvalidSetting(_)),
                "{change:?}: {error}"
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        }
        let error = save(&path, SettingsChange::DbPath(Some("a.db".into()))).unwrap_err();
        assert!(matches!(error, AppError::InvalidDbPath), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        assert_eq!(files_in(dir.path()), ["settings.json"]);
    }

    /// Also when the change would replace the very value that is wrong.
    #[test]
    fn save_leaves_an_invalid_file_as_it_was() {
        for content in [
            "{ not json\r\n",
            "",
            "[]",
            r#"{ "vlcPort": "9080" }"#,
            r#"{ "vlcPort": 0 }"#,
            r#"{ "vlcPort": 1, "vlcPort": 2 }"#,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            std::fs::write(&path, content).unwrap();

            let error = save(&path, SettingsChange::VlcPort(8080)).unwrap_err();
            assert!(
                matches!(error, AppError::InvalidSettings { .. }),
                "{content}: {error}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), content.as_bytes());
            assert_eq!(files_in(dir.path()), ["settings.json"]);
        }
    }

    #[test]
    fn save_without_a_file_starts_from_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let loaded = save(&path, SettingsChange::VlcPort(8080)).unwrap();

        let expected = Settings {
            vlc_port: 8080,
            ..Settings::default()
        };
        assert_eq!(loaded.settings, expected);
        assert_eq!(read_json(&path), serde_json::to_value(&expected).unwrap());
    }

    #[test]
    fn save_writes_the_path_of_the_database_in_one_form() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let db_path = dir.path().join("new.db");
        let written = db_path.to_str().unwrap().replace('\\', "/");

        let change = SettingsChange::DbPath(Some(written.into()));
        let loaded = save(&path, change).unwrap();
        assert_eq!(read_json(&path)["dbPath"], json!(db_path));
        assert_eq!(loaded.settings.db_path(), Some(db_path.as_path()));
        assert!(!db_path.exists());

        save(&path, SettingsChange::DbPath(Some(PathBuf::new()))).unwrap();
        assert_eq!(read_json(&path)["dbPath"], Value::Null);
    }

    fn state(file: &Path, settings: Settings) -> SettingsState {
        SettingsState::new(
            file.to_path_buf(),
            settings,
            PathBuf::from(r"C:\data\tracker.db"),
            PathBuf::from(r"C:\data\tracker.db"),
        )
    }

    #[test]
    fn the_window_gets_the_settings_and_the_databases_side_by_side() {
        let view = state(Path::new("settings.json"), Settings::default()).snapshot();
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            json!({
                "dbPath": null,
                "percentageRequiredToScrobble": 0.7,
                "liveMinutesRequiredToScrobble": 10.0,
                "vlcPassword": "password",
                "saveDate": true,
                "vlcPort": 9080,
                "trackVlc": true,
                "trackMpv": true,
                "thumbnailSource": "cover",
                "logLevel": "warn",
                "activeDbPath": r"C:\data\tracker.db",
                "defaultDbPath": r"C:\data\tracker.db",
                "isRestartNeeded": false
            })
        );
    }

    #[test]
    fn only_another_database_needs_a_restart() {
        for (db_path, expected) in [
            (None, false),
            (Some(""), false),
            (Some(r"c:/Data/tracker.db"), false),
            (Some(r"C:\data\other.db"), true),
            (Some("tracker.db"), true),
        ] {
            let settings = Settings {
                db_path: db_path.map(PathBuf::from),
                ..Settings::default()
            };
            let view = state(Path::new("settings.json"), settings).snapshot();
            assert_eq!(view.is_restart_needed, expected, "{db_path:?}");
        }
    }

    #[test]
    fn the_state_changes_only_after_a_successful_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let state = state(&path, load(&path).unwrap().settings);

        state.store(SettingsChange::SaveDate(false)).unwrap();
        assert!(!state.snapshot().settings.save_date);
        assert!(state.store(SettingsChange::VlcPort(0)).is_err());
        assert_eq!(state.snapshot().settings.vlc_port, 9080);

        // a change made by hand in the meantime is taken over as well
        std::fs::write(&path, r#"{ "vlcPort": 1234 }"#).unwrap();
        state.store(SettingsChange::TrackVlc(false)).unwrap();
        let settings = state.snapshot().settings;
        assert!(!settings.track_vlc);
        assert_eq!(settings.vlc_port, 1234);
    }
}
