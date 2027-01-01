import type { DiscordConfig, DiscordFile } from '@/types/discord'
import type { ScrobbleModel } from '@/types/scrobbles'
import { fileNameOf, foldersOf, isFileInFolder, isSamePath } from '@/lib/paths'

/** The file with its own AniList entry under this path, or `null`. */
export function findDiscordFile(path: string, config: DiscordConfig | null): DiscordFile | null {
  return config?.files.find(file => isSamePath(file.path, path)) ?? null
}

/**
 * Why the file of a scrobble cannot get an AniList entry, in a few words for the menu; `null` when it
 * can. An entry it already has can be removed all the same.
 */
export function anilistObstacle(scrobble: ScrobbleModel, config: DiscordConfig | null): string | null {
  const { location, source } = scrobble
  if (config === null)
    return 'Discord settings are not loaded'
  if (source === 'stream' || source === 'disc')
    return 'Not a file'
  // E.g. a scrobble from before Vidzi saved paths.
  if (location === null)
    return 'The path of this file was not saved'
  if (source === null)
    return 'Not a file'
  if (fileNameOf(location) === null)
    return 'This path cannot be used'
  if (!config.folders.some(folder => isFileInFolder(location, folder.path)))
    return 'Its folder is not on the Discord list'
  return null
}

/**
 * The folders that can be put on the Discord list for the file of a scrobble, from the nearest one.
 * Empty when the file is already in one from the list, or is not a file.
 */
export function addableFolders(scrobble: ScrobbleModel, config: DiscordConfig | null): string[] {
  const { location, source } = scrobble
  if (config === null || source !== 'file' || location === null)
    return []
  return config.folders.some(folder => isFileInFolder(location, folder.path))
    ? []
    : foldersOf(location)
}
