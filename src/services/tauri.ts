// The only module talking to Rust: commands (`invoke`), events (`listen`), the window and the
// JS sides of the dialog / log plugins. Every value from Rust is parsed with its Zod schema here;
// command errors (a rejected promise with the `AppError` message) propagate to the caller.

import type { UnlistenFn } from '@tauri-apps/api/event'
import type { AnilistEntry, DiscordConfig, FolderForm, FolderPreview } from '@/types/discord'
import type { FilesSort, Filters, FolderGrouping, FoldersSort, HistorySort, PageRequest, Period, ScrobbleChanges, ScrobbleTarget } from '@/types/query'
import type { FilesPage, FoldersPage, ScrobblesByPeriod, ScrobblesPage, TargetSummary, TotalTime } from '@/types/scrobbles'
import type { Settings, SettingsView } from '@/types/settings'
import type { Status } from '@/types/status'
import type { UpdateStatus } from '@/types/update'
import { getName } from '@tauri-apps/api/app'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open } from '@tauri-apps/plugin-dialog'
import { error as logErrorToFile } from '@tauri-apps/plugin-log'
import { z } from 'zod'
import { anilistEntrySchema, discordConfigSchema, folderPreviewSchema } from '@/types/discord'
import { filesPageSchema, foldersPageSchema, scrobblesByPeriodSchema, scrobblesPageSchema, targetSummarySchema, totalTimeSchema } from '@/types/scrobbles'
import { settingsViewSchema } from '@/types/settings'
import { statusSchema } from '@/types/status'
import { updateStatusSchema } from '@/types/update'

/** The protocol in `thumbnails.rs`. */
const THUMBNAIL_PROTOCOL = 'thumb'

const STATUS_CHANGED_EVENT = 'status-changed'
const SCROBBLES_CHANGED_EVENT = 'scrobbles-changed'
const WINDOW_SHOWN_EVENT = 'window-shown'
const UPDATE_CHANGED_EVENT = 'update-changed'
const DISCORD_CHANGED_EVENT = 'discord-changed'
const SETTINGS_CHANGED_EVENT = 'settings-changed'

/** The product name: "Vidzi", or "Vidzi (dev)" in development. */
export async function getAppName(): Promise<string> {
  return getName()
}

export async function getStatus(): Promise<Status> {
  return statusSchema.parse(await invoke<unknown>('get_status'))
}

export async function getUpdateStatus(): Promise<UpdateStatus> {
  return updateStatusSchema.parse(await invoke<unknown>('get_update_status'))
}

/** Resolves as soon as it has started; the outcome comes through `onUpdateChanged`. */
export async function installUpdate(): Promise<void> {
  await invoke('install_update')
}

export async function getSettings(): Promise<SettingsView> {
  return settingsViewSchema.parse(await invoke<unknown>('get_settings'))
}

/**
 * Saves one key of `settings.json`; the new state comes through `onSettingsChanged`. After a
 * rejection nothing has changed. It can quote the user's path, so its message must not be logged.
 */
export async function saveSetting<K extends keyof Settings>(key: K, value: Settings[K]): Promise<void> {
  await invoke('save_setting', {
    change: { [key]: value },
  })
}

export async function getDiscordConfig(): Promise<DiscordConfig> {
  return discordConfigSchema.parse(await invoke<unknown>('get_discord_config'))
}

// The changes return nothing; the new state comes through `onDiscordChanged`.

/** Off works at once, even when this rejects because it could not be saved. */
export async function setDiscordEnabled(enabled: boolean): Promise<void> {
  await invoke('set_discord_enabled', { enabled })
}

/** How long a paused file stays on Discord; 0 = it disappears at once. */
export async function setDiscordPauseMinutes(minutes: number): Promise<void> {
  await invoke('set_discord_pause_minutes', { minutes })
}

/** Adds one folder together with its form, or nothing. */
export async function addDiscordFolder(path: string, form: FolderForm): Promise<void> {
  await invoke('add_discord_folder', { path, form })
}

/** All or nothing. A rejection quotes the folder, so its message must not be logged. */
export async function addDiscordFolders(paths: string[]): Promise<void> {
  await invoke('add_discord_folders', { paths })
}

/** The title of the AniList entry changes wherever the same entry is used. */
export async function setDiscordFolder(path: string, form: FolderForm): Promise<void> {
  await invoke('set_discord_folder', { path, form })
}

export async function removeDiscordFolder(path: string): Promise<void> {
  await invoke('remove_discord_folder', { path })
}

/**
 * The file has to be inside a folder from the list. The title changes wherever the same entry is used.
 */
export async function setDiscordFileAnilist(path: string, entry: AnilistEntry): Promise<void> {
  await invoke('set_discord_file_anilist', { path, entry })
}

/** Also works for a file whose folder is no longer on the list. */
export async function removeDiscordFile(path: string): Promise<void> {
  await invoke('remove_discord_file', { path })
}

/** Asks AniList and saves nothing. */
export async function fetchAnilistEntry(link: string): Promise<AnilistEntry> {
  return anilistEntrySchema.parse(await invoke<unknown>('fetch_anilist_entry', { link }))
}

/** Saves nothing. Mistakes in the form are in the answer; it rejects when the folder cannot be read. */
export async function previewDiscordFolder(path: string, form: FolderForm): Promise<FolderPreview> {
  return folderPreviewSchema.parse(await invoke<unknown>('preview_discord_folder', { path, form }))
}

export async function getScrobbles(filters: Filters, page: PageRequest, sort: HistorySort | null): Promise<ScrobblesPage> {
  return scrobblesPageSchema.parse(await invoke<unknown>('get_scrobbles', { filters, page, sort }))
}

export async function getScrobblesByFile(filters: Filters, page: PageRequest, sort: FilesSort | null): Promise<FilesPage> {
  return filesPageSchema.parse(await invoke<unknown>('get_scrobbles_by_file', { filters, page, sort }))
}

export async function getScrobblesByFolder(
  filters: Filters,
  grouping: FolderGrouping,
  page: PageRequest,
  sort: FoldersSort | null,
): Promise<FoldersPage> {
  return foldersPageSchema.parse(await invoke<unknown>('get_scrobbles_by_folder', {
    filters,
    grouping,
    page,
    sort,
  }))
}

/**
 * The address of the picture of a scrobble, for `<img>`. Another `version` makes the window ask again:
 * a picture it already shows is otherwise reused without a question. Rust ignores it.
 */
export function thumbnailUrl(scrobbleId: string, version: number): string {
  return `${convertFileSrc(scrobbleId, THUMBNAIL_PROTOCOL)}?v=${version}`
}

export async function getTotalTime(filters: Filters): Promise<TotalTime> {
  return totalTimeSchema.parse(await invoke<unknown>('get_total_time', { filters }))
}

export async function getScrobblesByPeriod(filters: Filters, period: Period): Promise<ScrobblesByPeriod> {
  return scrobblesByPeriodSchema.parse(await invoke<unknown>('get_scrobbles_by_period', { filters, period }))
}

/** What is wrong with a regex for paths and file names; `null` when it is valid. */
export async function checkFileRegex(pattern: string): Promise<string | null> {
  return z.string().nullable().parse(await invoke<unknown>('check_file_regex', { pattern }))
}

/** How many scrobbles `updateScrobbles` or `deleteScrobbles` would reach. */
export async function getTargetSummary(target: ScrobbleTarget): Promise<TargetSummary> {
  return targetSummarySchema.parse(await invoke<unknown>('get_target_summary', { target }))
}

/** Resolves with the number of changed scrobbles; rejects when there are none. */
export async function updateScrobbles(target: ScrobbleTarget, changes: ScrobbleChanges): Promise<number> {
  return z.number().int().positive().parse(await invoke<unknown>('update_scrobbles', { target, changes }))
}

/**
 * Resolves with the number of deleted scrobbles; rejects when there are none. With `deleteAnilist`,
 * files without any scrobble left also lose their AniList entry.
 */
export async function deleteScrobbles(target: ScrobbleTarget, deleteAnilist: boolean): Promise<number> {
  return z.number().int().positive().parse(await invoke<unknown>('delete_scrobbles', { target, deleteAnilist }))
}

/** Imports a CSV file; resolves with the number of scrobbles added (all or nothing). */
export async function importCsv(path: string): Promise<number> {
  return z.number().int().nonnegative().parse(await invoke<unknown>('import_csv', { path }))
}

export async function openDataDir(): Promise<void> {
  await invoke('open_data_dir')
}

export async function openLogDir(): Promise<void> {
  await invoke('open_log_dir')
}

/**
 * The native "open file" dialog for a CSV file; `null` when the user cancels. A `folder` that no
 * longer exists is not an error: the dialog opens somewhere else.
 */
export async function pickCsvFile(folder: string | null): Promise<string | null> {
  return open({
    title: 'Import scrobbles from CSV',
    multiple: false,
    directory: false,
    defaultPath: folder ?? undefined,
    filters: [
      {
        name: 'CSV',
        extensions: ['csv'],
      },
    ],
  })
}

/** The native dialog for choosing the file of a scrobble; `null` when the user cancels. */
export async function pickFile(currentPath: string | null): Promise<string | null> {
  return open({
    title: 'Choose the file',
    multiple: false,
    directory: false,
    defaultPath: currentPath ?? undefined,
  })
}

/** The native dialog for choosing an existing database; `null` when the user cancels. */
export async function pickDatabaseFile(currentPath: string): Promise<string | null> {
  return open({
    title: 'Choose the database file',
    multiple: false,
    directory: false,
    defaultPath: currentPath,
    filters: [
      {
        name: 'Vidzi database',
        extensions: ['db'],
      },
      {
        name: 'All files',
        extensions: ['*'],
      },
    ],
  })
}

/** The native dialog for choosing one or more folders; `null` when the user cancels. */
export async function pickFolders(): Promise<string[] | null> {
  return open({
    title: 'Add folders shown on Discord',
    multiple: true,
    directory: true,
  })
}

/** Payloads that fail to parse are logged and dropped — the next status comes within a second. */
export function onStatusChanged(handler: (status: Status) => void): Promise<UnlistenFn> {
  return listen<unknown>(STATUS_CHANGED_EVENT, (event) => {
    const parsed = statusSchema.safeParse(event.payload)
    if (parsed.success)
      handler(parsed.data)
    else
      logError(`Invalid ${STATUS_CHANGED_EVENT} payload: ${parsed.error.message}`)
  })
}

export function onUpdateChanged(handler: (status: UpdateStatus) => void): Promise<UnlistenFn> {
  return listen<unknown>(UPDATE_CHANGED_EVENT, (event) => {
    const parsed = updateStatusSchema.safeParse(event.payload)
    if (parsed.success)
      handler(parsed.data)
    else
      logError(`Invalid ${UPDATE_CHANGED_EVENT} payload: ${parsed.error.message}`)
  })
}

export function onDiscordChanged(handler: (config: DiscordConfig) => void): Promise<UnlistenFn> {
  return listen<unknown>(DISCORD_CHANGED_EVENT, (event) => {
    const parsed = discordConfigSchema.safeParse(event.payload)
    if (parsed.success)
      handler(parsed.data)
    else
      logError(`Invalid ${DISCORD_CHANGED_EVENT} payload: ${parsed.error.message}`)
  })
}

export function onSettingsChanged(handler: (settings: SettingsView) => void): Promise<UnlistenFn> {
  return listen<unknown>(SETTINGS_CHANGED_EVENT, (event) => {
    const parsed = settingsViewSchema.safeParse(event.payload)
    if (parsed.success)
      handler(parsed.data)
    else
      logError(`Invalid ${SETTINGS_CHANGED_EVENT} payload: ${parsed.error.message}`)
  })
}

/** Fired after scrobbles were added or their watched time updated; carries no data. */
export function onScrobblesChanged(handler: () => void): Promise<UnlistenFn> {
  return listen(SCROBBLES_CHANGED_EVENT, () => handler())
}

/**
 * Whether the user can see the window. The tray hides it with Rust's `window.hide()`, which
 * WebView2 does not necessarily report through `document.visibilityState`, so ask the window too.
 */
export async function isWindowVisible(): Promise<boolean> {
  if (document.visibilityState !== 'visible')
    return false
  const window = getCurrentWindow()
  return await window.isVisible() && !(await window.isMinimized())
}

/** Fired by `show_main_window` in Rust: the tray icon, its menu or a second launch. */
export function onWindowShown(handler: () => void): Promise<UnlistenFn> {
  return listen(WINDOW_SHOWN_EVENT, () => handler())
}

/** The window got focus, e.g. after it was restored from the taskbar. */
export function onWindowFocused(handler: () => void): Promise<UnlistenFn> {
  return getCurrentWindow().onFocusChanged(({ payload: isFocused }) => {
    if (isFocused)
      handler()
  })
}

/**
 * The colour of the title bar; `null` follows Windows. On Windows, Tauri also passes the theme on to
 * WebView2, so `prefers-color-scheme` in the page changes with it.
 */
export async function setWindowTheme(theme: 'light' | 'dark' | null): Promise<void> {
  await getCurrentWindow().setTheme(theme)
}

/** Writes to the app's log file (and the dev console). Never throws. */
export function logError(message: string): void {
  console.error(message)
  // A failed log write has nowhere else to be reported; the console line above remains.
  logErrorToFile(message).catch(() => {})
}
