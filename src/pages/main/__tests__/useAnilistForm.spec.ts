import type { EffectScope } from 'vue'
import type { EntryOwner } from '../anilistEntries'
import type { AnilistEntry } from '@/types/discord'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { logError } from '@/services/tauri'
import { useAnilistForm } from '../useAnilistForm'

vi.mock('@/services/tauri', () => ({
  logError: vi.fn(),
}))

const first: AnilistEntry = { id: 1, title: 'First', coverUrl: null }
const second: AnilistEntry = { id: 2, title: 'Second', coverUrl: 'https://s4.anilist.co/2.jpg' }
const empty: EntryOwner = { path: 'F:\\Anime', anilist: null }
const withEntry: EntryOwner = { ...empty, anilist: first }

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

describe('useAnilistForm', () => {
  const fetchEntry = vi.fn<(link: string) => Promise<AnilistEntry>>()
  const save = vi.fn<(entry: AnilistEntry) => Promise<void>>()
  const saveWithoutEntry = vi.fn<() => Promise<void>>()
  const onFetched = vi.fn()
  const onSaved = vi.fn()
  let scope: EffectScope

  /** The form of a file, which needs an entry; with `isEntryOptional` the one of a folder. */
  function openForm(edited: EntryOwner, others: EntryOwner[] = [], isEntryOptional = false) {
    return scope.run(() => useAnilistForm({
      initialEntry: edited.anilist,
      // The other ones first: they are the ones that change while the form is open.
      owners: () => [...others, edited],
      fetchEntry,
      save,
      saveWithoutEntry: isEntryOptional
        ? saveWithoutEntry
        : undefined,
      onFetched,
      onSaved,
    }))!
  }

  /** Lets the promises that are already settled run their continuations. */
  async function settle(): Promise<void> {
    await vi.advanceTimersByTimeAsync(0)
  }

  beforeEach(() => {
    vi.useFakeTimers()
    vi.resetAllMocks()
    save.mockResolvedValue()
    saveWithoutEntry.mockResolvedValue()
    scope = effectScope()
  })

  afterEach(() => {
    scope.stop()
    vi.useRealTimers()
  })

  it('fetches, lets the title be corrected and saves', async () => {
    fetchEntry.mockResolvedValue(second)
    const form = openForm(empty)
    expect(form.canSave.value).toBe(false)

    form.link.value = 'anilist.co/anime/2'
    await form.fetchFromAnilist()
    expect(fetchEntry).toHaveBeenCalledExactlyOnceWith('anilist.co/anime/2')
    expect(form.title.value).toBe('Second')
    expect(onFetched).toHaveBeenCalledOnce()

    form.title.value = ' Better '
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...second, title: 'Better' })
    expect(onSaved).toHaveBeenCalledOnce()
  })

  it('does not save a file without an entry', async () => {
    const form = openForm(empty)
    form.link.value = 'anilist.co/anime/2'
    expect(form.isLinkUnused.value).toBe(false)
    expect(form.canSave.value).toBe(false)
    await form.submit()
    expect(save).not.toHaveBeenCalled()
    expect(onSaved).not.toHaveBeenCalled()
  })

  it('saves a folder without an entry, but not with a link that was not fetched', async () => {
    const form = openForm(empty, [], true)
    form.link.value = 'anilist.co/anime/2'
    expect(form.isLinkUnused.value).toBe(true)
    await form.submit()
    expect(saveWithoutEntry).not.toHaveBeenCalled()

    form.link.value = ' '
    await form.submit()
    expect(saveWithoutEntry).toHaveBeenCalledOnce()
    expect(save).not.toHaveBeenCalled()
    expect(onSaved).toHaveBeenCalledOnce()
  })

  it('removes the entry, also while another one is being fetched', async () => {
    const fetching = deferred<AnilistEntry>()
    fetchEntry.mockReturnValue(fetching.promise)
    const form = openForm(withEntry, [], true)
    void form.fetchFromAnilist()
    form.removeEntry()
    fetching.resolve(second)
    await settle()
    expect(form.currentEntry.value).toBeNull()
    expect(form.link.value).toBe('')
    expect(form.isFetching.value).toBe(false)
    await form.submit()
    expect(saveWithoutEntry).toHaveBeenCalledOnce()
    expect(save).not.toHaveBeenCalled()
  })

  it('tells what would be saved while the title is edited', () => {
    const form = openForm(withEntry)
    expect(form.currentEntry.value).toEqual(first)
    form.title.value = ' Mine '
    expect(form.currentEntry.value).toEqual({ ...first, title: 'Mine' })
  })

  it('fills in the title corrected elsewhere', async () => {
    fetchEntry.mockResolvedValue(second)
    const other = {
      path: 'G:\\Anime\\OP.mkv',
      anilist: { ...second, title: 'Corrected', coverUrl: null },
    }
    const form = openForm(empty, [other])
    await form.fetchFromAnilist()
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...second, title: 'Corrected' })
  })

  it('takes only the newest of two fetches', async () => {
    const older = deferred<AnilistEntry>()
    fetchEntry.mockReturnValueOnce(older.promise).mockResolvedValueOnce(second)
    const form = openForm(empty)
    form.link.value = '1'
    void form.fetchFromAnilist()
    // The same link again asks AniList nothing.
    void form.fetchFromAnilist()
    expect(fetchEntry).toHaveBeenCalledOnce()

    form.link.value = '2'
    await form.fetchFromAnilist()
    older.resolve(first)
    await settle()
    expect(form.entry.value).toEqual(second)
    expect(form.isFetching.value).toBe(false)
    expect(onFetched).toHaveBeenCalledOnce()
  })

  it('keeps the entry when a fetch fails, and logs no details', async () => {
    fetchEntry.mockRejectedValue('no such anime: secret')
    const form = openForm(withEntry)
    await form.fetchFromAnilist()
    expect(form.fetchError.value).toBe('no such anime: secret')
    expect(form.entry.value).toEqual(first)
    expect(form.canSave.value).toBe(true)
    expect(logError).toHaveBeenCalledExactlyOnceWith(expect.not.stringContaining('secret'))
  })

  it('does nothing after it is closed', async () => {
    const fetching = deferred<AnilistEntry>()
    const saving = deferred<void>()
    fetchEntry.mockReturnValue(fetching.promise)
    save.mockReturnValue(saving.promise)
    void openForm(withEntry).submit()
    const other = openForm(withEntry)
    void other.fetchFromAnilist()

    scope.stop()
    fetching.resolve(second)
    saving.resolve()
    await settle()
    expect(onSaved).not.toHaveBeenCalled()
    expect(other.entry.value).toEqual(first)
    expect(onFetched).not.toHaveBeenCalled()
  })

  it('does not undo what another form has saved for the same entry', async () => {
    const saved = { ...first, title: 'Corrected', coverUrl: 'https://s4.anilist.co/new.jpg' }
    const others: EntryOwner[] = []
    const untouched = openForm(withEntry, others)
    const corrected = openForm(withEntry, others)
    corrected.title.value = 'Mine'
    others.push({ path: 'G:\\Anime', anilist: saved })

    await untouched.submit()
    expect(save).toHaveBeenLastCalledWith(saved)
    await corrected.submit()
    expect(save).toHaveBeenLastCalledWith({ ...saved, title: 'Mine' })
  })

  it('keeps a title being corrected, and takes the new cover, when the same entry is fetched again', async () => {
    const fetched = { ...first, title: 'From AniList', coverUrl: 'https://s4.anilist.co/new.jpg' }
    fetchEntry.mockResolvedValue(fetched)
    const form = openForm(withEntry)
    form.title.value = 'Mine'
    await form.fetchFromAnilist()
    expect(form.title.value).toBe('Mine')
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...fetched, title: 'Mine' })

    fetchEntry.mockResolvedValue(second)
    await form.fetchFromAnilist()
    expect(form.title.value).toBe('Second')
  })

  it('does not save the old entry under a link that was not fetched', async () => {
    fetchEntry.mockResolvedValue(second)
    const form = openForm(withEntry)
    form.link.value = ` ${form.link.value} `
    expect(form.isLinkUnused.value).toBe(false)
    form.link.value = ''
    expect(form.canSave.value).toBe(true)

    form.link.value = ' anilist.co/anime/2 '
    expect(form.isLinkUnused.value).toBe(true)
    await form.submit()
    expect(save).not.toHaveBeenCalled()

    await form.fetchFromAnilist()
    expect(form.isLinkUnused.value).toBe(false)
    expect(form.canSave.value).toBe(true)
  })

  it.each(['', ' ', ' K '])('does not save the title "%s", too short for Discord', async (title) => {
    const form = openForm(withEntry)
    form.title.value = title
    await form.submit()
    expect(form.isTitleTooShort.value).toBe(true)
    expect(save).not.toHaveBeenCalled()
  })

  it('stays open when saving fails, and logs no details', async () => {
    save.mockRejectedValue('cannot save: secret')
    const form = openForm(withEntry)
    await form.submit()
    expect(form.saveError.value).toBe('cannot save: secret')
    expect(form.isSaving.value).toBe(false)
    expect(onSaved).not.toHaveBeenCalled()
    expect(logError).toHaveBeenCalledExactlyOnceWith(expect.not.stringContaining('secret'))
  })
})
