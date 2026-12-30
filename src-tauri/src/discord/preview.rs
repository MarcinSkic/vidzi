//! Which episode numbers a pattern finds in a folder, shown in the window before saving it (#35).
//! Only the names of the files are read, and nothing is written.

use std::path::Path;

use serde::Serialize;

use super::episode::EpisodePattern;
use super::presence::name_and_extension;
use crate::error::AppError;

/// Files with other extensions (subtitles, pictures, `desktop.ini`) are left out: nobody plays
/// them, and as files without a number they would only hide the real problems.
const VIDEO_EXTENSIONS: [&str; 14] = [
    "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "ogm", "rmvb", "ts", "webm",
    "wmv",
];

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodePreview {
    /// Sorted by name, whatever the letter case.
    pub files: Vec<EpisodeFile>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeFile {
    /// With the extension.
    pub name: String,
    pub episode: Option<u32>,
}

/// The files directly in `folder`, without those in subfolders. Reads the disk, so it must not
/// run on the main thread or on the async runtime.
pub fn preview(folder: &Path, pattern: &str) -> Result<EpisodePreview, AppError> {
    let pattern = EpisodePattern::new(pattern)?;
    // Not `AppError::File`, which names the path: the window shows the folder anyway, and the message
    // could get to the log.
    let names = read_file_names(folder)?;
    Ok(find_episodes(names, &pattern))
}

fn read_file_names(folder: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            // `lossy`: a name that is not proper Unicode is shown with `�` instead of failing.
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

fn find_episodes(names: Vec<String>, pattern: &EpisodePattern) -> EpisodePreview {
    let mut files = Vec::new();
    for name in names {
        // The same cutting as for a file that plays, so the preview shows what Discord will.
        let Some((stem, extension)) = name_and_extension(&name) else {
            continue;
        };
        if VIDEO_EXTENSIONS.contains(&extension.to_lowercase().as_str()) {
            let episode = pattern.find(stem);
            files.push(EpisodeFile { name, episode });
        }
    }
    files.sort_by_key(|file| file.name.to_lowercase());
    EpisodePreview { files }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::episode::DEFAULT_PATTERN;

    #[test]
    fn only_videos_directly_in_the_folder_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "show - 02.mkv",
            "Show - 01.MKV",
            "Show OP.mp4",
            "Show - 01.ass",
            "cover.jpg",
            "desktop.ini",
            "mkv",
        ] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        std::fs::create_dir(dir.path().join("OVA - 05.mkv")).unwrap();
        std::fs::write(dir.path().join("OVA - 05.mkv").join("a - 03.mkv"), "").unwrap();

        let files = preview(dir.path(), DEFAULT_PATTERN).unwrap().files;
        let files: Vec<(&str, Option<u32>)> = files
            .iter()
            .map(|file| (file.name.as_str(), file.episode))
            .collect();
        assert_eq!(
            files,
            [
                ("Show - 01.MKV", Some(1)),
                ("show - 02.mkv", Some(2)),
                ("Show OP.mp4", None),
            ]
        );

        let without_numbers = preview(dir.path(), "").unwrap().files;
        assert_eq!(without_numbers.len(), 3);
        assert!(without_numbers.iter().all(|file| file.episode.is_none()));
    }

    #[test]
    fn missing_folder_and_a_bad_pattern_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            preview(dir.path(), DEFAULT_PATTERN)
                .unwrap()
                .files
                .is_empty()
        );
        let error = preview(&dir.path().join("Secret"), DEFAULT_PATTERN).unwrap_err();
        assert!(matches!(error, AppError::Io(_)));
        assert!(!error.to_string().contains("Secret"), "{error}");
        assert!(matches!(preview(dir.path(), "("), Err(AppError::Regex(_))));
    }

    #[test]
    fn preview_has_the_shape_the_window_expects() {
        let pattern = EpisodePattern::new(DEFAULT_PATTERN).unwrap();
        let names = vec!["a.mkv".to_string(), "a - 02.mkv".to_string()];
        assert_eq!(
            serde_json::to_value(find_episodes(names, &pattern)).unwrap(),
            serde_json::json!({
                "files": [
                    { "name": "a - 02.mkv", "episode": 2 },
                    { "name": "a.mkv", "episode": null }
                ]
            })
        );
    }
}
