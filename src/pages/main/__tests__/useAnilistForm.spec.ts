import type { EffectScope } from 'vue'
import type { AnilistEntry, DiscordFolder, EpisodePreview } from '@/types/discord'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { logError } from '@/services/tauri'
import { useAnilistForm } from '../useAnilistForm'
import { TYPING_PAUSE_MS } from '../useFiltersForm'

vi.mock('@/services/tauri', () => ({
  logError: vi.fn(),
}))

const DEFAULT_REGEX = 'E(\\d+)'
const first: AnilistEntry = { id: 1, title: 'First', coverUrl: null }
const second: AnilistEntry = { id: 2, title: 'Second', coverUrl: 'https://s4.anilist.co/2.jpg' }
const empty: DiscordFolder = {
  path: 'F:\\Anime',
  shownText: 'fileName',
  anilist: null,
  episodeRegex: DEFAULT_REGEX,
}
const withEntry: DiscordFolder = { ...empty, shownText: 'anilist', anilist: first }

function previewOf(name: string): EpisodePreview {
  return {
    files: [
      { name, episode: 1 },
    ],
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

describe('useAnilistForm', () => {
  const fetchEntry = vi.fn<(link: string) => Promise<AnilistEntry>>()
  const previewEpisodes = vi.fn<(regex: string) => Promise<EpisodePreview>>()
  const save = vi.fn<(entry: AnilistEntry, episodeRegex: string) => Promise<void>>()
  const onSaved = vi.fn()
  let scope: EffectScope

  function openForm(folder: DiscordFolder, otherFolders: DiscordFolder[] = []) {
    return scope.run(() => useAnilistForm({
      folder,
      // The other ones first: they are the ones that change while the form is open.
      folders: () => [...otherFolders, folder],
      fetchEntry,
      previewEpisodes,
      save,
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
    previewEpisodes.mockResolvedValue(previewOf('a.mkv'))
    save.mockResolvedValue()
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
    expect(previewEpisodes).not.toHaveBeenCalled()

    form.link.value = 'anilist.co/anime/2'
    await form.fetchFromAnilist()
    expect(fetchEntry).toHaveBeenCalledExactlyOnceWith('anilist.co/anime/2')
    expect(form.title.value).toBe('Second')
    expect(previewEpisodes).toHaveBeenCalledExactlyOnceWith(DEFAULT_REGEX)

    form.title.value = ' Better '
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...second, title: 'Better' }, DEFAULT_REGEX)
    expect(onSaved).toHaveBeenCalledOnce()
  })

  it('fills in the title corrected in another folder', async () => {
    fetchEntry.mockResolvedValue(second)
    const other = {
      ...withEntry,
      path: 'G:\\Anime',
      anilist: { ...second, title: 'Corrected', coverUrl: null },
    }
    const form = openForm(empty, [other])
    await form.fetchFromAnilist()
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...second, title: 'Corrected' }, DEFAULT_REGEX)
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
    other.typeRegex('(1)')
    previewEpisodes.mockClear()

    scope.stop()
    fetching.resolve(second)
    saving.resolve()
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
    expect(onSaved).not.toHaveBeenCalled()
    expect(other.entry.value).toEqual(first)
    expect(previewEpisodes).not.toHaveBeenCalled()
  })

  it('previews a typed pattern once, after a pause, and ignores an older answer', async () => {
    const older = deferred<EpisodePreview>()
    previewEpisodes.mockReturnValueOnce(older.promise)
    const form = openForm(withEntry)
    form.typeRegex('(')
    form.typeRegex('(1)')
    older.resolve(previewOf('old.mkv'))
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS - 1)
    expect(form.preview.value).toBeNull()
    expect(form.isPreviewing.value).toBe(true)

    await vi.advanceTimersByTimeAsync(1)
    expect(previewEpisodes).toHaveBeenCalledTimes(2)
    expect(previewEpisodes).toHaveBeenLastCalledWith('(1)')
    expect(form.preview.value).toEqual(previewOf('a.mkv'))
    expect(form.isPreviewing.value).toBe(false)
  })

  it('clears the error of a pattern once it is edited, and asks nothing about an empty one', async () => {
    const form = openForm(withEntry)
    previewEpisodes.mockRejectedValue('bad pattern')
    form.typeRegex('(')
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
    expect(form.previewError.value).toBe('bad pattern')

    form.typeRegex('(1')
    expect(form.previewError.value).toBeNull()
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
    expect(form.previewError.value).toBe('bad pattern')

    previewEpisodes.mockClear()
    form.setRegex('')
    expect(form.previewError.value).toBeNull()
    expect(form.isPreviewing.value).toBe(false)
    expect(previewEpisodes).not.toHaveBeenCalled()
  })

  it('saves a new pattern while the folder cannot be read', async () => {
    previewEpisodes.mockRejectedValue('the disk is not there')
    const form = openForm(withEntry)
    form.setRegex('(1)')
    await settle()
    expect(form.previewError.value).toBe('the disk is not there')
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith(first, '(1)')
  })

  it('does not undo what another form has saved for the same entry', async () => {
    const saved = { ...first, title: 'Corrected', coverUrl: 'https://s4.anilist.co/new.jpg' }
    const others: DiscordFolder[] = []
    const untouched = openForm(withEntry, others)
    const corrected = openForm(withEntry, others)
    corrected.title.value = 'Mine'
    others.push({ ...withEntry, path: 'G:\\Anime', anilist: saved })

    await untouched.submit()
    expect(save).toHaveBeenLastCalledWith(saved, DEFAULT_REGEX)
    await corrected.submit()
    expect(save).toHaveBeenLastCalledWith({ ...saved, title: 'Mine' }, DEFAULT_REGEX)
  })

  it('keeps a title being corrected, and takes the new cover, when the same entry is fetched again', async () => {
    const fetched = { ...first, title: 'From AniList', coverUrl: 'https://s4.anilist.co/new.jpg' }
    fetchEntry.mockResolvedValue(fetched)
    const form = openForm(withEntry)
    form.title.value = 'Mine'
    await form.fetchFromAnilist()
    expect(form.title.value).toBe('Mine')
    await form.submit()
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...fetched, title: 'Mine' }, DEFAULT_REGEX)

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
