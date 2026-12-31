import type { AnilistEntry } from '@/types/discord'
import { isSamePath } from '@/lib/paths'

/** A folder or a file from the Discord settings. */
export interface EntryOwner {
  path: string
  anilist: AnilistEntry | null
}

/** The entry as it is saved now, or `null` when nothing has it. All folders and files with it share it. */
export function findSavedEntry(entryId: number, owners: EntryOwner[]): AnilistEntry | null {
  return owners.find(owner => owner.anilist?.id === entryId)?.anilist ?? null
}

/**
 * The fetched entry with the title already saved for it, if a folder or a file has it: saving the one
 * from AniList would undo the user's correction everywhere.
 */
export function withSavedTitle(fetched: AnilistEntry, owners: EntryOwner[]): AnilistEntry {
  const saved = findSavedEntry(fetched.id, owners)
  return saved
    ? { ...fetched, title: saved.title }
    : fetched
}

/** Whether something other than `path` has the entry, so that its title changes there too. */
export function isUsedElsewhere(entryId: number, path: string, owners: EntryOwner[]): boolean {
  return owners.some(owner => owner.anilist?.id === entryId && !isSamePath(owner.path, path))
}
