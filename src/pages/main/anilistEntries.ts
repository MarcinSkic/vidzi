import type { AnilistEntry, DiscordFolder } from '@/types/discord'

/** The entry as it is saved now, or `null` when no folder has it. All folders with it share it. */
export function findSavedEntry(entryId: number, folders: DiscordFolder[]): AnilistEntry | null {
  return folders.find(folder => folder.anilist?.id === entryId)?.anilist ?? null
}

/**
 * The fetched entry with the title already saved for it, if any folder has it: saving the one from
 * AniList would undo the user's correction everywhere.
 */
export function withSavedTitle(fetched: AnilistEntry, folders: DiscordFolder[]): AnilistEntry {
  const saved = findSavedEntry(fetched.id, folders)
  return saved
    ? { ...fetched, title: saved.title }
    : fetched
}

/** Whether a folder other than `path` has the entry, so that its title changes there too. */
export function isUsedElsewhere(entryId: number, path: string, folders: DiscordFolder[]): boolean {
  return folders.some(folder => folder.path !== path && folder.anilist?.id === entryId)
}
