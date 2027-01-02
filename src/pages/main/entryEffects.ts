import type { DiscordConfig } from '@/types/discord'
import type { ScrobbleChanges } from '@/types/query'
import type { OwnEntry } from '@/types/scrobbles'
import { fileNameOf, fileUrlToPath, isFileInFolder, isSamePath } from '@/lib/paths'

/** What an edit would do with the AniList entries of single files. */
export interface EntryEffects {
  /** No scrobble has the old path any more. */
  moved: number
  /** Other scrobbles still have the old path. */
  copied: number
  /** Nobody has the old path any more, and the new one has its own entry or cannot have any. */
  removed: number
  /** A new path is in none of the folders on the Discord list, so its entry does nothing yet. */
  isOutsideFolders: boolean
}

/** The path that the file of an entry gets; the same one when it does not change. */
function newPathOf(entry: OwnEntry, changes: ScrobbleChanges): string {
  if (changes.location !== null)
    return fileUrlToPath(changes.location) ?? changes.location
  if (!changes.renameInPath || changes.fileName === null || entry.renamable === 0)
    return entry.path
  return `${entry.path.slice(0, entry.path.lastIndexOf('\\') + 1)}${changes.fileName}`
}

/**
 * The same decisions as `move_entries` in `db/editing.rs`, only to tell the user in advance; what
 * happens is decided there.
 */
export function entryEffects(entries: OwnEntry[], changes: ScrobbleChanges, config: DiscordConfig | null): EntryEffects {
  const effects: EntryEffects = {
    moved: 0,
    copied: 0,
    removed: 0,
    isOutsideFolders: false,
  }
  const taken = config?.files.map(file => file.path) ?? []
  for (const entry of entries) {
    const newPath = newPathOf(entry, changes)
    if (isSamePath(newPath, entry.path))
      continue
    // A new name leaves the paths that do not end with the old one.
    const changed = changes.location === null
      ? entry.renamable
      : entry.count
    const isOldPathFree = changed >= entry.total
    const getsEntry = fileNameOf(newPath) !== null && !taken.some(path => isSamePath(path, newPath))
    if (getsEntry) {
      taken.push(newPath)
      if (isOldPathFree)
        effects.moved++
      else
        effects.copied++
      if (config !== null && !config.folders.some(folder => isFileInFolder(newPath, folder.path)))
        effects.isOutsideFolders = true
    }
    else if (isOldPathFree) {
      effects.removed++
    }
  }
  return effects
}

/** The label of the checkbox, or `null` when there is nothing to ask about. */
export function entryEffectsLabel({ moved, copied, removed }: EntryEffects): string | null {
  const total = moved + copied + removed
  if (total === 0)
    return null
  if (total === 1) {
    if (moved === 1)
      return 'Move the AniList entry of this file to the new path'
    return copied === 1
      ? 'Copy the AniList entry of this file to the new path; other scrobbles still have the old one'
      : 'Remove the AniList entry of the old path, which no scrobble has any more'
  }
  const parts = [
    moved > 0 && `${moved} moved`,
    copied > 0 && `${copied} copied`,
    removed > 0 && `${removed} removed`,
  ].filter(Boolean)
  return `Update the AniList entries of files: ${parts.join(', ')}`
}

/** The files that a deletion leaves without any scrobble. */
export function freedEntries(entries: OwnEntry[]): number {
  return entries.filter(entry => entry.count >= entry.total).length
}
