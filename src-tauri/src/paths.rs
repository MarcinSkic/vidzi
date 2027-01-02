//! Where the app keeps its files (D7): the standard Tauri directories of the app's
//! identifier. `pnpm tauri:dev` uses the identifier `me.skic.vidzi.dev`, so development
//! gets its own directories and never sees the release data.

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

use crate::error::AppError;

pub const SETTINGS_FILE_NAME: &str = "settings.json";
pub const DEFAULT_DB_FILE_NAME: &str = "tracker.db";
/// Downloaded pictures. Everything in it can be deleted, it is downloaded again when needed.
const IMAGES_DIR_NAME: &str = "images";
/// Written when the app fails to start, so a release build (no console) leaves a trace.
pub const STARTUP_ERROR_FILE_NAME: &str = "startup-error.txt";
/// Name used in the system temp directory, where other apps' files live too.
const STARTUP_ERROR_TEMP_FILE_NAME: &str = "vidzi-startup-error.txt";

/// Identifier suffix of the dev config (`src-tauri/tauri.dev.conf.json`).
const DEV_IDENTIFIER_SUFFIX: &str = ".dev";

/// The app's directories, resolved once in `setup` and kept as Tauri state.
#[derive(Debug, Clone)]
pub struct AppDirs {
    /// `%APPDATA%\<identifier>\` — settings.
    pub config: PathBuf,
    /// `%LOCALAPPDATA%\<identifier>\` — the default database and the downloaded pictures.
    pub data: PathBuf,
    /// `%LOCALAPPDATA%\<identifier>\logs\` — log files and `startup-error.txt`.
    pub logs: PathBuf,
}

impl AppDirs {
    /// Asks Tauri for the directories of this app and creates them if needed.
    pub fn resolve<R: Runtime>(app: &AppHandle<R>) -> Result<Self, AppError> {
        let path = app.path();
        let dirs = Self {
            config: path.app_config_dir()?,
            data: path.app_local_data_dir()?,
            logs: path.app_log_dir()?,
        };
        for dir in [&dirs.config, &dirs.data, &dirs.logs] {
            std::fs::create_dir_all(dir).map_err(|source| AppError::File {
                path: dir.clone(),
                source,
            })?;
        }
        Ok(dirs)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join(SETTINGS_FILE_NAME)
    }

    pub fn default_db_file(&self) -> PathBuf {
        self.data.join(DEFAULT_DB_FILE_NAME)
    }

    /// Created by `ImageCache` when it has the first picture.
    pub fn images_dir(&self) -> PathBuf {
        self.data.join(IMAGES_DIR_NAME)
    }
}

/// D7 safety net: a debug build must run with the dev identifier, otherwise it would use the
/// release directories (and through `dbPath` possibly the real database). A plain `cargo run`
/// builds with the release identifier, so it stops here.
pub fn check_dev_identifier(identifier: &str, debug_build: bool) -> Result<(), AppError> {
    if debug_build && !identifier.ends_with(DEV_IDENTIFIER_SUFFIX) {
        Err(AppError::DevConfigMissing(identifier.to_string()))
    } else {
        Ok(())
    }
}

/// Where to write a start-up failure: the log directory if it is known, otherwise the system
/// temp directory (e.g. when the dev check above failed — the release directories must not
/// even be created then).
pub fn startup_error_file(logs_dir: Option<&Path>, temp_dir: &Path) -> PathBuf {
    match logs_dir {
        Some(dir) => dir.join(STARTUP_ERROR_FILE_NAME),
        None => temp_dir.join(STARTUP_ERROR_TEMP_FILE_NAME),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> AppDirs {
        AppDirs {
            config: PathBuf::from(r"C:\Roaming\me.skic.vidzi.dev"),
            data: PathBuf::from(r"C:\Local\me.skic.vidzi.dev"),
            logs: PathBuf::from(r"C:\Local\me.skic.vidzi.dev\logs"),
        }
    }

    #[test]
    fn files_are_built_from_the_directories() {
        assert_eq!(
            dirs().settings_file(),
            PathBuf::from(r"C:\Roaming\me.skic.vidzi.dev\settings.json")
        );
        assert_eq!(
            dirs().default_db_file(),
            PathBuf::from(r"C:\Local\me.skic.vidzi.dev\tracker.db")
        );
        assert_eq!(
            dirs().images_dir(),
            PathBuf::from(r"C:\Local\me.skic.vidzi.dev\images")
        );
    }

    #[test]
    fn debug_build_needs_the_dev_identifier() {
        assert!(check_dev_identifier("me.skic.vidzi.dev", true).is_ok());
        assert!(matches!(
            check_dev_identifier("me.skic.vidzi", true),
            Err(AppError::DevConfigMissing(_))
        ));
        // ".dev" must be the suffix, not just somewhere in the name
        assert!(check_dev_identifier("me.skic.dev.vidzi", true).is_err());
    }

    #[test]
    fn release_build_accepts_any_identifier() {
        assert!(check_dev_identifier("me.skic.vidzi", false).is_ok());
    }

    #[test]
    fn startup_error_goes_to_logs_or_temp() {
        let temp = Path::new(r"C:\Temp");
        assert_eq!(
            startup_error_file(Some(&dirs().logs), temp),
            PathBuf::from(r"C:\Local\me.skic.vidzi.dev\logs\startup-error.txt")
        );
        assert_eq!(
            startup_error_file(None, temp),
            PathBuf::from(r"C:\Temp\vidzi-startup-error.txt")
        );
    }
}
