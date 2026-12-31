import type { EntryOwner } from './anilistEntries'
import type { AnilistEntry } from '@/types/discord'
import { computed, onScopeDispose, shallowRef } from 'vue'
import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'
import { findSavedEntry, withSavedTitle } from './anilistEntries'

/** Discord refuses a shorter text. Counted as in `presence.rs`: in UTF-16 units, like `length`. */
const TITLE_MIN_LENGTH = 2

interface AnilistFormOptions {
  /** As it was when the form opened. Later changes of it must not replace what the user types. */
  initialEntry: AnilistEntry | null
  /** All folders and files that can have an entry, as they are now. */
  owners: () => EntryOwner[]
  fetchEntry: (link: string) => Promise<AnilistEntry>
  save: (entry: AnilistEntry) => Promise<void>
  /** Given only when the entry is optional: saves the rest of the form. */
  saveWithoutEntry?: () => Promise<void>
  onFetched: () => void
  onSaved: () => void
}

/**
 * The part of the AniList form that is the same for a folder and a file. Errors are shown but logged
 * without their messages, which can quote the user's path, link or pattern.
 */
export function useAnilistForm({
  initialEntry,
  owners,
  fetchEntry,
  save,
  saveWithoutEntry,
  onFetched,
  onSaved,
}: AnilistFormOptions) {
  // With a link, so that "Fetch" can also refresh the cover of the current entry.
  const link = shallowRef(initialEntry
    ? `https://anilist.co/anime/${initialEntry.id}`
    : '')
  const entry = shallowRef(initialEntry)
  const title = shallowRef(initialEntry?.title ?? '')
  const isFetching = shallowRef(false)
  const fetchError = shallowRef<string | null>(null)
  const isSaving = shallowRef(false)
  const saveError = shallowRef<string | null>(null)

  const isTitleTooShort = computed(() => title.value.trim().length < TITLE_MIN_LENGTH)

  /** The link that gave the current entry. */
  const entryLink = shallowRef(link.value)

  const isEntryOptional = saveWithoutEntry !== undefined

  /** Saving now would save the old entry, or none, although the field shows a link to another one. */
  const isLinkUnused = computed(() => {
    const typed = link.value.trim()
    return (entry.value !== null || isEntryOptional) && typed !== '' && typed !== entryLink.value
  })

  const canSave = computed(() => {
    const isEntryReady = entry.value === null
      ? isEntryOptional
      : !isTitleTooShort.value
    return isEntryReady && !isFetching.value && !isLinkUnused.value
  })

  /** What the form has put into the title field; anything else there comes from the user. */
  let filledTitle = title.value
  let hasFetched = false
  let isClosed = false
  let latestFetch = 0
  let latestLink = ''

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
      entry.value = withSavedTitle(fetched, owners())
      entryLink.value = requestedLink
      hasFetched = true
      // A correction not saved yet stays when only the cover is refreshed.
      if (!isCorrected) {
        title.value = entry.value.title
        filledTitle = title.value
      }
      saveError.value = null
      onFetched()
    }
    catch (error) {
      if (request !== latestFetch)
        return
      logError('Fetching an AniList entry failed')
      fetchError.value = errorMessage(error)
    }
    isFetching.value = false
  }

  /** Leaves the form without an entry; nothing is saved yet. A fetch under way no longer counts. */
  function removeEntry(): void {
    if (isSaving.value)
      return
    latestFetch++
    isFetching.value = false
    fetchError.value = null
    saveError.value = null
    link.value = ''
    entryLink.value = ''
    title.value = ''
    filledTitle = ''
    hasFetched = false
    entry.value = null
  }

  /**
   * What the user has not changed here is taken as it is saved now: another form with the same
   * entry may have changed it since this one was opened.
   */
  function entryToSave(current: AnilistEntry): AnilistEntry {
    const saved = findSavedEntry(current.id, owners())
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

  /** The entry as it would be saved now. */
  const currentEntry = computed(() => entry.value && entryToSave(entry.value))

  async function submit(): Promise<void> {
    if (!canSave.value || isSaving.value)
      return
    isSaving.value = true
    saveError.value = null
    try {
      if (currentEntry.value !== null)
        await save(currentEntry.value)
      else
        await saveWithoutEntry?.()
      if (!isClosed)
        onSaved()
    }
    catch (error) {
      logError('Saving the Discord settings of a folder or file failed')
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
    link,
    entry,
    currentEntry,
    title,
    isFetching,
    fetchError,
    isSaving,
    saveError,
    isTitleTooShort,
    isLinkUnused,
    canSave,
    fetchFromAnilist,
    removeEntry,
    submit,
  }
}
