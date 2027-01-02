//! What a form would show for the files of a folder, for the window before saving it (#35, #37). Only
//! the names of the files are read, and nothing is written.

use std::path::Path;

use serde::Serialize;

use super::name_parts::{NameParser, NamePattern};
use super::presence::{find_file, name_and_extension};
use super::template::Renderer;
use crate::anilist::AnilistEntry;
use crate::db::discord::{DiscordFile, DiscordFolder, FolderForm};
use crate::error::AppError;

/// Stands for the title written in a file, which only a player can read.
const TITLE_PLACEHOLDER: &str = "‹title›";

/// Files with other extensions (subtitles, pictures, `desktop.ini`) are left out: nobody plays
/// them, and as files without a number they would only hide the real problems.
const VIDEO_EXTENSIONS: [&str; 14] = [
    "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "ogm", "rmvb", "ts", "webm",
    "wmv",
];

/// A field that is not valid has its error here, and then there are no files.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderPreview {
    pub name_regex_error: Option<String>,
    /// Both lines are checked only with a valid regex, because they may use its groups.
    pub line1_error: Option<String>,
    pub line2_error: Option<String>,
    /// The names of the groups in the regex, which are fields of the templates.
    pub groups: Vec<String>,
    /// Sorted by name, whatever the letter case.
    pub files: Vec<PreviewFile>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFile {
    /// With the extension.
    pub name: String,
    pub index: Option<u32>,
    /// `None` = nothing is shown for the file.
    pub line1: Option<String>,
    pub line2: Option<String>,
}

/// The files directly in the folder at `path`, without those in subfolders. `own_files` are the files
/// with their own entry. Reads the disk, so it must not run on the main thread or on the async
/// runtime.
pub fn preview(
    path: String,
    form: FolderForm,
    own_files: &[DiscordFile],
) -> Result<FolderPreview, AppError> {
    let mut result = FolderPreview::default();
    let pattern = match NamePattern::new(&form.name_regex) {
        Ok(pattern) => pattern,
        Err(error) => {
            result.name_regex_error = Some(error.to_string());
            return Ok(result);
        }
    };
    result.groups = pattern.group_names();
    let renderer = Renderer::default();
    let line1 = renderer.check_first_line(&form.line1, &result.groups);
    let line2 = renderer.check(&form.line2, &result.groups);
    // `err` keeps only the error of a result.
    result.line1_error = line1.err().map(|error| error.to_string());
    result.line2_error = line2.err().map(|error| error.to_string());
    if result.line1_error.is_some() || result.line2_error.is_some() {
        return Ok(result);
    }

    // Not `AppError::File`, which names the path: the window shows the folder anyway, and the message
    // could get to the log.
    let names = read_file_names(Path::new(&path))?;
    // Trimmed as when it is saved, but not checked: with a title too short there is just nothing to
    // show.
    let anilist = form.anilist.map(|entry| AnilistEntry {
        title: entry.title.trim().to_string(),
        ..entry
    });
    // Folders and files with the same entry share its title, so saving the form would change it for
    // these files too.
    let mut own_files = own_files.to_vec();
    if let Some(entry) = &anilist {
        for file in &mut own_files {
            if file.anilist.id == entry.id {
                file.anilist = entry.clone();
            }
        }
    }
    let folder = DiscordFolder {
        path,
        anilist,
        name_regex: form.name_regex,
        line1: form.line1,
        line2: form.line2,
        // Only for the lists, so it changes nothing here.
        thumbnail_source: form.thumbnail_source,
    };
    result.files = preview_files(names, folder, &own_files, &renderer);
    Ok(result)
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

fn preview_files(
    names: Vec<String>,
    folder: DiscordFolder,
    own_files: &[DiscordFile],
    renderer: &Renderer,
) -> Vec<PreviewFile> {
    let mut parser = NameParser::default();
    // Only this folder: a file directly in it cannot be in a deeper one from the list.
    let folders = [folder];
    let mut files = Vec::new();
    for name in names {
        let Some((_, extension)) = name_and_extension(&name) else {
            continue;
        };
        if !VIDEO_EXTENSIONS.contains(&extension.to_lowercase().as_str()) {
            continue;
        }
        // From here on the same way as for a file that plays, so the preview shows what Discord will.
        let location = format!(r"{}\{name}", folders[0].path);
        let mut file = PreviewFile {
            name,
            index: None,
            line1: None,
            line2: None,
        };
        if let Some(found) = find_file(&location, &folders, own_files) {
            let fields = found.fields(Some(TITLE_PLACEHOLDER.to_string()), &mut parser);
            file.index = fields.name_parts.index;
            if let Some(content) = found.content(&fields, renderer) {
                file.line1 = Some(content.text);
                file.line2 = content.state;
            }
        }
        files.push(file);
    }
    files.sort_by_key(|file| file.name.to_lowercase());
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::name_parts::DEFAULT_PATTERN;
    use crate::discord::template::DEFAULT_LINE1;

    fn form(name_regex: &str, line1: &str, line2: &str) -> FolderForm {
        FolderForm {
            anilist: None,
            name_regex: name_regex.to_string(),
            line1: line1.to_string(),
            line2: line2.to_string(),
            thumbnail_source: None,
        }
    }

    fn entry(title: &str) -> AnilistEntry {
        AnilistEntry {
            id: 1,
            title: title.to_string(),
            cover_url: None,
        }
    }

    /// A folder with these empty files.
    fn folder_with(names: &[&str]) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let path = dir.path().to_str().unwrap().to_string();
        (dir, path)
    }

    /// Each file as `name | index | line 1 | line 2`, `-` for what is missing.
    fn shown(preview: &FolderPreview) -> Vec<String> {
        let mut files = Vec::new();
        for file in &preview.files {
            let index = file.index.map(|index| index.to_string());
            let or_dash = |text: &Option<String>| text.clone().unwrap_or("-".to_string());
            files.push(format!(
                "{} | {} | {} | {}",
                file.name,
                or_dash(&index),
                or_dash(&file.line1),
                or_dash(&file.line2)
            ));
        }
        files
    }

    #[test]
    fn only_videos_directly_in_the_folder_are_listed() {
        let (dir, path) = folder_with(&[
            "show - 02.mkv",
            "Show - 01.MKV",
            "Show OP.mp4",
            "Show - 01.ass",
            "cover.jpg",
            "desktop.ini",
            "mkv",
        ]);
        std::fs::create_dir(dir.path().join("OVA - 05.mkv")).unwrap();
        std::fs::write(dir.path().join("OVA - 05.mkv").join("a - 03.mkv"), "").unwrap();

        let form = form(DEFAULT_PATTERN, DEFAULT_LINE1, "Episode {{ index }}");
        assert_eq!(
            shown(&preview(path, form, &[]).unwrap()),
            [
                "Show - 01.MKV | 1 | Show - 01 | Episode 1",
                "show - 02.mkv | 2 | show - 02 | Episode 2",
                "Show OP.mp4 | - | Show OP | -",
            ]
        );
    }

    #[test]
    fn entries_groups_and_the_title_are_used() {
        let (_dir, path) = folder_with(&["Show OP2.mkv", "Show ED.mkv", "Own.mkv"]);
        let own = DiscordFile {
            path: format!(r"{path}\OWN.mkv"),
            // another entry than the one in the form
            anilist: AnilistEntry {
                id: 2,
                ..entry("Own title")
            },
        };
        let mut form = form(
            r"(?<type>OP|ED)(?<number>\d*)",
            "{{ anilist }}",
            "{{ {'OP': 'Opening'}[type] or type }} {{ number or title }}",
        );
        form.anilist = Some(entry("Season"));
        let result = preview(path.clone(), form.clone(), std::slice::from_ref(&own)).unwrap();
        assert_eq!(result.groups, ["type", "number"]);
        assert_eq!(
            shown(&result),
            [
                "Own.mkv | - | Own title | -",
                "Show ED.mkv | - | Season | ED ‹title›",
                "Show OP2.mkv | - | Season | Opening 2",
            ]
        );

        // too short for Discord: no error, but nothing shown either
        form.anilist = Some(entry("K"));
        let result = preview(path, form, &[own]).unwrap();
        assert_eq!(result.line1_error, None);
        assert_eq!(shown(&result)[1], "Show ED.mkv | - | - | -");
    }

    /// Saving the form changes the title everywhere, so the preview must not show the old one.
    #[test]
    fn entry_shared_with_a_file_is_taken_from_the_form() {
        let (_dir, path) = folder_with(&["Own.mkv"]);
        let own = DiscordFile {
            path: format!(r"{path}\Own.mkv"),
            anilist: entry("Old title"),
        };
        let mut form = form("", "<{{ anilist }}>", "");
        form.anilist = Some(entry(" Corrected "));
        let result = preview(path, form, &[own]).unwrap();
        assert_eq!(shown(&result), ["Own.mkv | - | <Corrected> | -"]);
    }

    #[test]
    fn error_stands_next_to_its_field_and_there_are_no_files() {
        let (_dir, path) = folder_with(&["Show - 01.mkv"]);
        let errors = |name_regex: &str, line1: &str, line2: &str| {
            let result = preview(path.clone(), form(name_regex, line1, line2), &[]).unwrap();
            assert!(result.files.is_empty());
            [
                result.name_regex_error.is_some(),
                result.line1_error.is_some(),
                result.line2_error.is_some(),
            ]
        };
        // the lines are not checked without the regex
        assert_eq!(errors("(", "{{ a", "{{ b"), [true, false, false]);
        assert_eq!(errors("", " ", ""), [false, true, false]);
        assert_eq!(errors("", "{{ a }}", "{{ b }}"), [false, true, true]);
        assert_eq!(errors("(a)", "a", "{{ b }}"), [false, false, true]);
    }

    #[test]
    fn missing_folder_is_an_error_without_its_name() {
        let (_dir, path) = folder_with(&[]);
        let form = form(DEFAULT_PATTERN, DEFAULT_LINE1, "");
        let result = preview(path.clone(), form.clone(), &[]).unwrap();
        assert_eq!(result, FolderPreview::default());
        let error = preview(format!(r"{path}\Secret"), form, &[]).unwrap_err();
        assert!(matches!(error, AppError::Io(_)));
        assert!(!error.to_string().contains("Secret"), "{error}");
    }

    #[test]
    fn preview_has_the_shape_the_window_expects() {
        let (_dir, path) = folder_with(&["ab.mkv", "ab - 02.mkv"]);
        let form = form(DEFAULT_PATTERN, "{{ file }}", "Episode {{ index }}");
        assert_eq!(
            serde_json::to_value(preview(path, form, &[]).unwrap()).unwrap(),
            serde_json::json!({
                "nameRegexError": null,
                "line1Error": null,
                "line2Error": null,
                "groups": [],
                "files": [
                    {
                        "name": "ab - 02.mkv",
                        "index": 2,
                        "line1": "ab - 02",
                        "line2": "Episode 2"
                    },
                    { "name": "ab.mkv", "index": null, "line1": "ab", "line2": null }
                ]
            })
        );
    }
}
