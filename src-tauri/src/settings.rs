use std::path::Path;

use log::LevelFilter;
use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// `settings.json` — the same file, keys and defaults as `Models/Settings.cs` (D8).
///
/// `#[serde(default)]` on the struct means: a key missing from the file takes its value
/// from `Settings::default()` below. Unknown keys are ignored when reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub db_path: Option<String>,
    pub percentage_required_to_scrobble: f64,
    pub vlc_password: String,
    pub save_date: bool,
    /// A string in the file, as in C#; validated to a port number where it is used (F2).
    pub vlc_port: String,
    /// Only used by the C# version (HTTP API). Kept so a settings file written by this app
    /// still has every key the C# version knows (rollback, D6).
    pub server_port: String,
    pub log_level: LogLevel,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            db_path: None,
            percentage_required_to_scrobble: 0.7,
            vlc_password: "password".to_string(),
            save_date: true,
            vlc_port: "9080".to_string(),
            server_port: "9518".to_string(),
            log_level: LogLevel::Warning,
        }
    }
}

impl Settings {
    /// `dbPath` with an empty string treated as "not set".
    pub fn db_path(&self) -> Option<&str> {
        self.db_path.as_deref().filter(|path| !path.is_empty())
    }
}

/// .NET `LogLevel` names. Written in camelCase like C# does (`"warning"`); read
/// case-insensitively (`"Warning"` works too) through `TryFrom<String>` below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "String")]
pub enum LogLevel {
    Trace,
    Debug,
    Information,
    Warning,
    Error,
    Critical,
    None,
}

impl TryFrom<String> for LogLevel {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "trace" => Ok(LogLevel::Trace),
            "debug" => Ok(LogLevel::Debug),
            "information" => Ok(LogLevel::Information),
            "warning" => Ok(LogLevel::Warning),
            "error" => Ok(LogLevel::Error),
            "critical" => Ok(LogLevel::Critical),
            "none" => Ok(LogLevel::None),
            _ => Err(format!("unknown logLevel \"{value}\"")),
        }
    }
}

impl LogLevel {
    /// Maps the .NET level onto the `log` crate. `log` has no "critical", so it becomes `Error`.
    pub fn to_level_filter(self) -> LevelFilter {
        match self {
            LogLevel::Trace => LevelFilter::Trace,
            LogLevel::Debug => LevelFilter::Debug,
            LogLevel::Information => LevelFilter::Info,
            LogLevel::Warning => LevelFilter::Warn,
            LogLevel::Error | LogLevel::Critical => LevelFilter::Error,
            LogLevel::None => LevelFilter::Off,
        }
    }
}

/// Settings plus a warning to show the user (D8): a broken file must not go unnoticed,
/// as it does today in the invisible console of the C# version. Managed as Tauri state
/// so the status (F2/F3) can display the warning.
#[derive(Debug, Clone)]
pub struct LoadedSettings {
    pub settings: Settings,
    pub warning: Option<String>,
}

/// Reads `settings.json` from `dir`. Missing file → writes the defaults and uses them.
/// Malformed file → defaults + warning; the file itself is left untouched (like C#).
pub fn load(dir: &Path) -> Result<LoadedSettings, AppError> {
    let path = dir.join(SETTINGS_FILE_NAME);

    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let settings = Settings::default();
            std::fs::write(&path, serde_json::to_string_pretty(&settings)?)?;
            return Ok(LoadedSettings {
                settings,
                warning: None,
            });
        }
        Err(error) => return Err(error.into()),
    };

    Ok(match parse(&text) {
        Ok(settings) => LoadedSettings {
            settings,
            warning: None,
        },
        Err(error) => LoadedSettings {
            settings: Settings::default(),
            warning: Some(format!(
                "Settings file {} is in the wrong format ({error}); using default settings",
                path.display()
            )),
        },
    })
}

/// Parses the file content. A JSON `null` means defaults, like `?? settings` in C#.
fn parse(text: &str) -> Result<Settings, serde_json::Error> {
    let settings: Option<Settings> = serde_json::from_str(text)?;
    Ok(settings.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_take_defaults_and_unknown_keys_are_ignored() {
        let settings = parse(r#"{ "vlcPassword": "secret", "somethingNew": 1 }"#).unwrap();
        assert_eq!(settings.vlc_password, "secret");
        assert_eq!(settings.percentage_required_to_scrobble, 0.7);
        assert_eq!(settings.vlc_port, "9080");
        assert_eq!(settings.log_level, LogLevel::Warning);
        assert_eq!(settings.db_path, None);
    }

    #[test]
    fn reads_a_full_csharp_file() {
        let json = r#"{"dbPath":"G:\\data\\tracker.db","percentageRequiredToScrobble":0.5,
            "vlcPassword":"p","saveDate":false,"vlcPort":"8080","serverPort":"9518","logLevel":"information"}"#;
        let settings = parse(json).unwrap();
        assert_eq!(settings.db_path(), Some(r"G:\data\tracker.db"));
        assert_eq!(settings.percentage_required_to_scrobble, 0.5);
        assert!(!settings.save_date);
        assert_eq!(settings.vlc_port, "8080");
        assert_eq!(settings.log_level, LogLevel::Information);
    }

    #[test]
    fn log_level_is_case_insensitive() {
        let settings = parse(r#"{ "logLevel": "Debug" }"#).unwrap();
        assert_eq!(settings.log_level, LogLevel::Debug);
    }

    #[test]
    fn unknown_log_level_or_wrong_type_rejects_the_file() {
        assert!(parse(r#"{ "logLevel": "verbose" }"#).is_err());
        // C# fails the same way: vlcPort must be a string.
        assert!(parse(r#"{ "vlcPort": 9080 }"#).is_err());
    }

    #[test]
    fn null_means_defaults() {
        assert_eq!(parse("null").unwrap(), Settings::default());
    }

    #[test]
    fn empty_db_path_counts_as_unset() {
        let settings = parse(r#"{ "dbPath": "" }"#).unwrap();
        assert_eq!(settings.db_path(), None);
    }

    #[test]
    fn log_levels_map_onto_log_crate() {
        assert_eq!(LogLevel::Information.to_level_filter(), LevelFilter::Info);
        assert_eq!(LogLevel::Warning.to_level_filter(), LevelFilter::Warn);
        assert_eq!(LogLevel::Critical.to_level_filter(), LevelFilter::Error);
        assert_eq!(LogLevel::None.to_level_filter(), LevelFilter::Off);
    }

    #[test]
    fn load_writes_csharp_compatible_defaults_when_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warning.is_none());

        let written: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(SETTINGS_FILE_NAME)).unwrap(),
        )
        .unwrap();
        assert_eq!(
            written,
            serde_json::json!({
                "dbPath": null,
                "percentageRequiredToScrobble": 0.7,
                "vlcPassword": "password",
                "saveDate": true,
                "vlcPort": "9080",
                "serverPort": "9518",
                "logLevel": "warning"
            })
        );
    }

    #[test]
    fn load_keeps_a_malformed_file_and_returns_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS_FILE_NAME);
        std::fs::write(&path, "{ not json").unwrap();

        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warning.unwrap().contains("wrong format"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn load_reads_an_existing_file_without_rewriting_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS_FILE_NAME);
        let content = r#"{"vlcPassword":"x","serverPort":"1234"}"#;
        std::fs::write(&path, content).unwrap();

        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded.settings.vlc_password, "x");
        assert!(loaded.warning.is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }
}
