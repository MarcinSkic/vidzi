use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use log::LevelFilter;
use serde::{Deserialize, Serialize};

use crate::discord::presence::path_parts;
use crate::error::AppError;

/// `settings.json` in `app_config_dir()` (D8). Read once at start-up.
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
    pub vlc_password: String,
    /// Store when a file was played (`played_at`); off = `NULL`.
    pub save_date: bool,
    pub vlc_port: u16,
    pub log_level: LogLevel,
    /// Full paths of the folders whose files may be shown on Discord, subfolders included. Empty =
    /// nothing is ever sent there.
    pub discord_safe_folders: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            db_path: None,
            percentage_required_to_scrobble: 0.7,
            live_minutes_required_to_scrobble: 10.0,
            vlc_password: "password".to_string(),
            save_date: true,
            vlc_port: 9080,
            log_level: LogLevel::Warn,
            discord_safe_folders: Vec::new(),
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

/// Settings plus warnings about unknown keys (typos). Managed as Tauri state so the status
/// (F2/F3) can display the warnings; they are also logged at start-up.
#[derive(Debug, Clone)]
pub struct LoadedSettings {
    pub settings: Settings,
    pub warnings: Vec<String>,
}

/// Reads the settings file. Missing file → writes the defaults and uses them.
/// Invalid file (syntax, type, unknown value, out of range) → `AppError::InvalidSettings`,
/// and the app refuses to start (D8); the file itself is never rewritten.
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
    for (index, folder) in settings.discord_safe_folders.iter().enumerate() {
        // Windows drops spaces and dots at the end of a name, so no file would ever be found in
        // such a folder, and the user would not know why.
        let is_usable = match path_parts(folder) {
            Some(parts) => !parts.iter().any(|part| part.ends_with([' ', '.'])),
            None => false,
        };
        if !is_usable {
            // Which entry, not what it says: the reason goes to the log.
            return Err(format!(
                "discordSafeFolders: entry {} must be a full path (a drive such as F:\\Anime, or \
                 \\\\server\\share) without \".\" and \"..\", \
                 and no name in it may end with a space or a dot",
                index + 1
            ));
        }
    }

    let warnings = file
        .unknown
        .keys()
        .map(|key| format!("Unknown key \"{key}\" in settings.json is ignored"))
        .collect();
    Ok(LoadedSettings { settings, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_take_defaults() {
        let loaded = parse(r#"{ "vlcPassword": "secret" }"#).unwrap();
        assert_eq!(loaded.settings.vlc_password, "secret");
        assert_eq!(loaded.settings.percentage_required_to_scrobble, 0.7);
        assert_eq!(loaded.settings.live_minutes_required_to_scrobble, 10.0);
        assert_eq!(loaded.settings.vlc_port, 9080);
        assert_eq!(loaded.settings.log_level, LogLevel::Warn);
        assert_eq!(loaded.settings.db_path, None);
        assert!(loaded.settings.discord_safe_folders.is_empty());
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn reads_every_key() {
        let json = r#"{"dbPath":"D:\\data\\tracker.db","percentageRequiredToScrobble":0.5,
            "liveMinutesRequiredToScrobble":2.5,
            "vlcPassword":"p","saveDate":false,"vlcPort":8080,"logLevel":"info",
            "discordSafeFolders":["F:\\Anime"]}"#;
        let loaded = parse(json).unwrap();
        let settings = loaded.settings;
        assert_eq!(settings.db_path(), Some(Path::new(r"D:\data\tracker.db")));
        assert_eq!(settings.percentage_required_to_scrobble, 0.5);
        assert_eq!(settings.live_minutes_required_to_scrobble, 2.5);
        assert_eq!(settings.vlc_password, "p");
        assert!(!settings.save_date);
        assert_eq!(settings.vlc_port, 8080);
        assert_eq!(settings.log_level, LogLevel::Info);
        assert_eq!(settings.discord_safe_folders, [r"F:\Anime"]);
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

    /// Puts the folders into `settings.json` as text and reads them back.
    fn parse_safe_folders(folders: &[&str]) -> Result<LoadedSettings, String> {
        parse(&serde_json::json!({ "discordSafeFolders": folders }).to_string())
    }

    #[test]
    fn discord_safe_folders_may_be_any_full_path() {
        let folders = [
            r"F:\Anime",
            r"f:\Zażółć gęślą\",
            "F:/Films/Old",
            r"F:\",
            r"\\nas\films",
            "//nas/films/anime",
        ];
        let loaded = parse_safe_folders(&folders).unwrap();
        assert_eq!(loaded.settings.discord_safe_folders, folders);
        assert!(loaded.warnings.is_empty());
        assert!(parse_safe_folders(&[]).is_ok());
    }

    #[test]
    fn discord_safe_folder_that_is_not_a_full_path_is_an_error() {
        for folder in [
            "",
            " ",
            "Anime",
            r"\Anime",
            "F:",
            "F:Anime",
            r"\\nas",
            r"\\?\F:\Anime",
            r"F:\Anime\..",
            r"F:\.\Anime",
            "F:/Anime/../Films",
            "file:///F:/Anime",
            r"F:\Anime ",
            r"F:\Anime.",
            r"F:\Anime \Show",
            r"F:\Anime.\",
            r"\\nas\films ",
        ] {
            let reason = parse_safe_folders(&[r"F:\Films", folder]).unwrap_err();
            assert!(
                reason.contains("discordSafeFolders: entry 2 "),
                "{folder}: {reason}"
            );
            assert!(!reason.contains("Films"), "{reason}");
        }
        assert!(parse(r#"{ "discordSafeFolders": null }"#).is_err());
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
                "logLevel": "warn",
                "discordSafeFolders": []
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
                "no live minutes",
                r#"{ "liveMinutesRequiredToScrobble": 0 }"#,
                "liveMinutesRequiredToScrobble",
            ),
            (
                "relative folder",
                r#"{ "discordSafeFolders": ["Anime"] }"#,
                "discordSafeFolders",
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
        assert_eq!(loaded.settings.vlc_password, "x");
        assert_eq!(loaded.settings.vlc_port, 1234);
        // a file from before this key existed: the default, without a warning
        assert_eq!(loaded.settings.live_minutes_required_to_scrobble, 10.0);
        assert!(loaded.warnings.is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }
}
