import type { AnilistEntry, DiscordFolder, EpisodePreview } from '@/types/discord'
import { computed, onScopeDispose, shallowRef } from 'vue'
import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'
import { findSavedEntry, withSavedTitle } from './anilistEntries'
import { useEpisodePreview } from './useEpisodePreview'

/** Discord refuses a shorter text. Counted as in `presence.rs`: in UTF-16 units, like `length`. */
const TITLE_MIN_LENGTH = 2

interface AnilistFormOptions {
  /** As it was when the form opened. Later changes of it must not replace what the user types. */
  folder: DiscordFolder
  /** All folders on the list, as they are now. */
  folders: () => DiscordFolder[]
  fetchEntry: (link: string) => Promise<AnilistEntry>
  previewEpisodes: (regex: string) => Promise<EpisodePreview>
  save: (entry: AnilistEntry, episodeRegex: string) => Promise<void>
  onSaved: () => void
}

/**
 * The AniList form of a folder. Errors are shown but logged without their messages, which can quote
 * the user's folder, link or pattern.
 */
export function useAnilistForm({
  folder,
  folders,
  fetchEntry,
  previewEpisodes,
  save,
  onSaved,
}: AnilistFormOptions) {
  // With a link, so that "Fetch" can also refresh the cover of the current entry.
  const link = shallowRef(folder.anilist
    ? `https://anilist.co/anime/${folder.anilist.id}`
    : '')
  const entry = shallowRef(folder.anilist)
  const title = shallowRef(folder.anilist?.title ?? '')
  const isFetching = shallowRef(false)
  const fetchError = shallowRef<string | null>(null)
  const isSaving = shallowRef(false)
  const saveError = shallowRef<string | null>(null)

  const episodes = useEpisodePreview(folder.episodeRegex, previewEpisodes)

  const isTitleTooShort = computed(() => title.value.trim().length < TITLE_MIN_LENGTH)

  /** The link that gave the current entry. */
  const entryLink = shallowRef(link.value)

  /** Saving now would save the old entry, although the field shows a link to another one. */
  const isLinkUnused = computed(() => {
    const typed = link.value.trim()
    return entry.value !== null && typed !== '' && typed !== entryLink.value
  })

  // An error of the preview does not count: it can also mean an unplugged disk, and Rust checks the
  // pattern before saving anything.
  const canSave = computed(() =>
    entry.value !== null && !isFetching.value && !isTitleTooShort.value && !isLinkUnused.value)

  /** What the form has put into the title field; anything else there comes from the user. */
  let filledTitle = title.value
  let hasFetched = false
  let isClosed = false
  let latestFetch = 0
  let latestLink = ''

  if (entry.value !== null)
    void episodes.loadPreview()

  /** A second click with the same link waits for the first; with another one, the newer wins. */
  async function fetchFromAnilist(): Promise<void> {
    if (isSaving.value || (isFetching.value && link.value.trim() === latestLink))
      return
    const requestedLink = link.value.trim()
    latestLink = requestedLink
    const request = ++latestFetch
    isFetching.value = true
    fetchError.value = null
    try {
      const fetched = await fetchEntry(requestedLink)
      if (request !== latestFetch)
        return
      const isCorrected = entry.value?.id === fetched.id && title.value !== filledTitle
      entry.value = withSavedTitle(fetched, folders())
      entryLink.value = requestedLink
      hasFetched = true
      // A correction not saved yet stays when only the cover is refreshed.
      if (!isCorrected) {
        title.value = entry.value.title
        filledTitle = title.value
      }
      saveError.value = null
      void episodes.loadPreview()
    }
    catch (error) {
      if (request !== latestFetch)
        return
      logError('Fetching an AniList entry failed')
      fetchError.value = errorMessage(error)
    }
    isFetching.value = false
  }

  /**
   * What the user has not changed here is taken as it is saved now: the form of another folder with
   * the same entry may have changed it since this one was opened.
   */
  function entryToSave(current: AnilistEntry): AnilistEntry {
    const saved = findSavedEntry(current.id, folders())
    return {
      id: current.id,
      title: saved && title.value === filledTitle
        ? saved.title
        : title.value.trim(),
      coverUrl: saved && !hasFetched
        ? saved.coverUrl
        : current.coverUrl,
    }
  }

  async function submit(): Promise<void> {
    if (entry.value === null || !canSave.value || isSaving.value)
      return
    isSaving.value = true
    saveError.value = null
    try {
      await save(entryToSave(entry.value), episodes.episodeRegex.value)
      if (!isClosed)
        onSaved()
    }
    catch (error) {
      logError('Saving the AniList entry of a Discord folder failed')
      saveError.value = errorMessage(error)
    }
    finally {
      isSaving.value = false
    }
  }

  onScopeDispose(() => {
    isClosed = true
    latestFetch++
  })

  return {
    ...episodes,
    link,
    entry,
    title,
    isFetching,
    fetchError,
    isSaving,
    saveError,
    isTitleTooShort,
    isLinkUnused,
    canSave,
    fetchFromAnilist,
    submit,
  }
}
