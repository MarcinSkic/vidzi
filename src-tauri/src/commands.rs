//! Tauri commands for the window (F3): status, the statistics, CSV import and opening
//! the app's folders.
//!
//! The database commands are `async`: Tauri runs a plain `fn` command on the main thread, which
//! a query must not block. They take `AppHandle` (an owned handle) rather than a borrowed
//! `State<…>`, because the work moves to another thread (`with_db`) and must own what it uses.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, State};

use crate::anilist::{self, AnilistEntry};
use crate::db::discord::{DiscordConfig, ShownText};
use crate::db::filters::{self, Filters};
use crate::db::paging::{PageRequest, PageResult};
use crate::db::scrobbles::{
    self, DEFAULT_FILES_SORT, DEFAULT_HISTORY_SORT, FilesSort, GroupedByFile, HistorySort, Period,
    ScrobbleModel, ScrobblesByPeriod, TotalTime,
};
use crate::db::{self, csv_import, with_db};
use crate::discord::preview::EpisodePreview;
use crate::discord::state::{self, DiscordState};
use crate::error::AppError;
use crate::paths::AppDirs;
use crate::settings::LoadedSettings;
use crate::status::{Status, StatusState};
use crate::updater::{self, UpdateStatus, UpdaterState};

/// The current status; later changes arrive as the `status-changed` event.
/// `State<'_, T>` hands out a reference to a value given to `app.manage` in `lib.rs`.
#[tauri::command]
pub fn get_status(status: State<'_, StatusState>) -> Result<Status, AppError> {
    Ok(status.snapshot())
}

/// Whether there is an update; later changes arrive as the `update-changed` event.
#[tauri::command]
pub fn get_update_status(updater: State<'_, UpdaterState>) -> UpdateStatus {
    updater.snapshot()
}

/// Starts installing the update found earlier. Returns at once; the outcome arrives as
/// `update-changed`, or the app ends and the installer starts it again.
#[tauri::command]
pub fn install_update(app: AppHandle) {
    updater::install(&app);
}

/// What may be shown on Discord; later changes arrive as the `discord-changed` event, also those
/// made by the commands below.
#[tauri::command]
pub fn get_discord_config(discord: State<'_, DiscordState>) -> DiscordConfig {
    discord.snapshot()
}

/// Switching off works at once, even when saving it fails and this returns an error.
#[tauri::command]
pub async fn set_discord_enabled(app: AppHandle, enabled: bool) -> Result<(), AppError> {
    state::set_enabled(&app, enabled).await
}

/// Adds the folders picked in the window, or none if one of them cannot be used. Those already on
/// the list are skipped.
#[tauri::command]
pub async fn add_discord_folders(app: AppHandle, paths: Vec<String>) -> Result<(), AppError> {
    state::add_folders(&app, paths).await
}

/// What is shown for the files of the folder. AniList only when the folder already has an entry.
#[tauri::command]
pub async fn set_discord_folder_text(
    app: AppHandle,
    path: String,
    shown_text: ShownText,
) -> Result<(), AppError> {
    state::set_folder_text(&app, path, shown_text).await
}

#[tauri::command]
pub async fn remove_discord_folder(app: AppHandle, path: String) -> Result<(), AppError> {
    state::remove_folder(&app, path).await
}

/// Asks AniList about the anime under `link`, for the form of a folder or a file. Saves
/// nothing.
#[tauri::command]
pub async fn fetch_anilist_entry(link: String) -> Result<AnilistEntry, AppError> {
    anilist::fetch(&link).await
}

/// Saves the form of a folder and switches the folder to AniList. The title belongs to the entry,
/// so it changes in all folders and files with the same one.
#[tauri::command]
pub async fn set_discord_folder_anilist(
    app: AppHandle,
    path: String,
    entry: AnilistEntry,
    episode_regex: String,
) -> Result<(), AppError> {
    state::set_folder_anilist(&app, path, entry, episode_regex).await
}

/// Gives a single file its own entry, which goes before the setting of its folder. The file has to be
/// inside a folder from the list. The title belongs to the entry here too.
#[tauri::command]
pub async fn set_discord_file_anilist(
    app: AppHandle,
    path: String,
    entry: AnilistEntry,
) -> Result<(), AppError> {
    state::set_file_anilist(&app, path, entry).await
}

/// From now on the setting of the folder decides about the file again.
#[tauri::command]
pub async fn remove_discord_file(app: AppHandle, path: String) -> Result<(), AppError> {
    state::remove_file(&app, path).await
}

/// The videos directly in a folder from the list, with the episode numbers that `regex` finds.
#[tauri::command]
pub async fn preview_episodes(
    app: AppHandle,
    path: String,
    regex: String,
) -> Result<EpisodePreview, AppError> {
    state::preview_episodes(&app, &path, regex).await
}

/// One page of the history. Without `page`: the first 100 rows; without `sort`: newest first.
#[tauri::command]
pub async fn get_scrobbles(
    app: AppHandle,
    filters: Filters,
    page: Option<PageRequest>,
    sort: Option<HistorySort>,
) -> Result<PageResult<ScrobbleModel>, AppError> {
    let page = page.unwrap_or_default();
    let sort = sort.unwrap_or(DEFAULT_HISTORY_SORT);
    // `move`: the closure takes `filters` with it to the database thread.
    with_db(&app, move |conn| {
        scrobbles::list_page(conn, &filters, sort, page)
    })
    .await
}

/// One page of the statistics per file. Without `sort`: most played first.
#[tauri::command]
pub async fn get_scrobbles_by_file(
    app: AppHandle,
    filters: Filters,
    page: Option<PageRequest>,
    sort: Option<FilesSort>,
) -> Result<PageResult<GroupedByFile>, AppError> {
    let page = page.unwrap_or_default();
    let sort = sort.unwrap_or(DEFAULT_FILES_SORT);
    with_db(&app, move |conn| {
        scrobbles::group_by_file_page(conn, &filters, sort, page)
    })
    .await
}

/// Total video length and total watched time of the matching scrobbles.
#[tauri::command]
pub async fn get_total_time(app: AppHandle, filters: Filters) -> Result<TotalTime, AppError> {
    with_db(&app, move |conn| scrobbles::total_time(conn, &filters)).await
}

/// Statistics per year, month or day (local time) of the matching scrobbles.
#[tauri::command]
pub async fn get_scrobbles_by_period(
    app: AppHandle,
    filters: Filters,
    period: Period,
) -> Result<ScrobblesByPeriod, AppError> {
    with_db(&app, move |conn| {
        scrobbles::by_period(conn, &filters, period)
    })
    .await
}

/// What is wrong with a file name regex; `None` (`null` in the window) when it is valid.
/// `async` only to stay off the main thread: some patterns take a while to compile.
#[tauri::command]
pub async fn check_file_name_regex(pattern: String) -> Option<String> {
    filters::file_name_regex_error(&pattern)
}

/// Imports the CSV file at `path` (picked in the window with the dialog plugin) and returns the
/// number of scrobbles added. All or nothing.
///
/// Accepts any path from the page, deliberately: the frontend is our own local code (no
/// remote content), and the file is only read and parsed as CSV, never executed or written.
#[tauri::command]
pub async fn import_csv(app: AppHandle, path: PathBuf) -> Result<usize, AppError> {
    let file_path = path.clone();
    // Reading the file is blocking I/O too, so it happens on the database thread as well.
    let count = with_db(&app, move |conn| {
        let file = File::open(&file_path).map_err(|source| AppError::File {
            path: file_path.clone(),
            source,
        })?;
        csv_import::import_csv(conn, BufReader::new(file))
    })
    .await?;
    log::info!("Imported {count} scrobbles from {}", path.display());
    if count > 0 {
        db::notify_scrobbles_changed(&app);
    }
    Ok(count)
}

/// Opens the folder of the database in use in Explorer — the `dbPath` one if set, so the user
/// finds the file the app really writes to.
#[tauri::command]
pub fn open_data_dir(
    dirs: State<'_, AppDirs>,
    loaded: State<'_, LoadedSettings>,
) -> Result<(), AppError> {
    let db_file = db::db_path(&loaded.settings, &dirs.default_db_file());
    // `absolute` makes a relative `dbPath` usable and turns `/` into `\`, which Explorer needs;
    // the file exists (the app opened it), so it has a parent.
    let db_file = std::path::absolute(&db_file).map_err(|source| AppError::File {
        path: db_file.clone(),
        source,
    })?;
    let dir = db_file.parent().unwrap_or(dirs.data.as_path());
    open_in_explorer(dir)
}

/// Opens the log folder in Explorer.
#[tauri::command]
pub fn open_log_dir(dirs: State<'_, AppDirs>) -> Result<(), AppError> {
    open_in_explorer(&dirs.logs)
}

/// Starts Explorer on a folder. Simpler than a plugin: no extra crate and no permission that
/// would let the page open arbitrary paths — the folders are fixed here, in Rust.
fn open_in_explorer(dir: &Path) -> Result<(), AppError> {
    // Not waited for: Explorer hands the window over to the running shell and exits (with
    // code 1 even on success), so there is nothing to wait for or check.
    std::process::Command::new("explorer")
        .arg(dir)
        .spawn()
        .map_err(|source| AppError::File {
            path: dir.to_path_buf(),
            source,
        })?;
    Ok(())
}
