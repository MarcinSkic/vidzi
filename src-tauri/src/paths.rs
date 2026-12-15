use std::path::{Path, PathBuf};

use crate::error::AppError;

/// Overrides the data directory in every build (used for the side-by-side test in F5).
pub const DATA_DIR_ENV: &str = "VLC_TRACKER_DATA_DIR";

/// Folder name under `%LOCALAPPDATA%` — the same one the C# version uses.
const RELEASE_DIR_NAME: &str = "VlcTracker";
/// Debug builds never touch the real data (D7).
const DEBUG_DIR_NAME: &str = "VlcTracker-dev";

/// Written when the app fails to start, so a release build (no console) leaves a trace.
pub const STARTUP_ERROR_FILE_NAME: &str = "startup-error.txt";
/// Name used in the system temp directory, where other apps' files live too.
const STARTUP_ERROR_TEMP_FILE_NAME: &str = "vlc-tracker-startup-error.txt";

/// Where to write a start-up failure: the data directory if it could be resolved,
/// otherwise the system temp directory.
pub fn startup_error_file(data_dir: Option<&Path>, temp_dir: &Path) -> PathBuf {
    match data_dir {
        Some(dir) => dir.join(STARTUP_ERROR_FILE_NAME),
        None => temp_dir.join(STARTUP_ERROR_TEMP_FILE_NAME),
    }
}

/// Returns the data directory (settings, default DB, logs) and creates it if needed.
pub fn data_dir() -> Result<PathBuf, AppError> {
    let dir = resolve_data_dir(
        std::env::var_os(DATA_DIR_ENV).map(PathBuf::from),
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        cfg!(debug_assertions),
    )?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Pure part of [`data_dir`], so it can be tested without touching environment variables.
fn resolve_data_dir(
    override_dir: Option<PathBuf>,
    local_app_data: Option<PathBuf>,
    debug: bool,
) -> Result<PathBuf, AppError> {
    // An empty variable (`set VLC_TRACKER_DATA_DIR=`) counts as "not set".
    if let Some(dir) = override_dir.filter(|dir| !dir.as_os_str().is_empty()) {
        return Ok(dir);
    }

    let base = local_app_data
        .filter(|dir| !dir.as_os_str().is_empty())
        .ok_or_else(|| std::io::Error::other("the LOCALAPPDATA environment variable is not set"))?;
    let name = if debug {
        DEBUG_DIR_NAME
    } else {
        RELEASE_DIR_NAME
    };
    Ok(base.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_build_uses_dev_directory() {
        let dir = resolve_data_dir(None, Some(PathBuf::from(r"C:\Local")), true).unwrap();
        assert_eq!(dir, PathBuf::from(r"C:\Local\VlcTracker-dev"));
    }

    #[test]
    fn release_build_uses_the_csharp_directory() {
        let dir = resolve_data_dir(None, Some(PathBuf::from(r"C:\Local")), false).unwrap();
        assert_eq!(dir, PathBuf::from(r"C:\Local\VlcTracker"));
    }

    #[test]
    fn env_override_wins_in_every_build() {
        for debug in [true, false] {
            let dir = resolve_data_dir(
                Some(PathBuf::from(r"D:\Test")),
                Some(PathBuf::from(r"C:\Local")),
                debug,
            )
            .unwrap();
            assert_eq!(dir, PathBuf::from(r"D:\Test"));
        }
    }

    #[test]
    fn empty_override_is_ignored() {
        let dir =
            resolve_data_dir(Some(PathBuf::new()), Some(PathBuf::from(r"C:\Local")), true).unwrap();
        assert_eq!(dir, PathBuf::from(r"C:\Local\VlcTracker-dev"));
    }

    #[test]
    fn startup_error_goes_to_data_dir_or_temp() {
        let temp = Path::new(r"C:\Temp");
        assert_eq!(
            startup_error_file(Some(Path::new(r"C:\Data")), temp),
            PathBuf::from(r"C:\Data\startup-error.txt")
        );
        assert_eq!(
            startup_error_file(None, temp),
            PathBuf::from(r"C:\Temp\vlc-tracker-startup-error.txt")
        );
    }

    #[test]
    fn missing_local_app_data_is_an_error() {
        assert!(resolve_data_dir(None, None, false).is_err());
    }
}
