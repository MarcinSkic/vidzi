import type { EffectScope } from 'vue'
import type { DiscordFile, FolderForm, FolderPreview } from '@/types/discord'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, shallowRef } from 'vue'
import { TYPING_PAUSE_MS } from '../useFiltersForm'
import { useFolderPreview } from '../useFolderPreview'

const initialForm: FolderForm = {
  anilist: null,
  nameRegex: 'E(\\d+)',
  line1: '{{ file }}',
  line2: '',
  thumbnailSource: null,
}

const valid: FolderPreview = {
  nameRegexError: null,
  line1Error: null,
  line2Error: null,
  groups: [],
  files: [],
}

function previewOf(name: string): FolderPreview {
  return {
    ...valid,
    files: [
      {
        name,
        index: 1,
        line1: name,
        line2: null,
      },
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

describe('useFolderPreview', () => {
  const load = vi.fn<(path: string, form: FolderForm) => Promise<FolderPreview>>()
  const path = shallowRef('F:\\Anime')
  const form = shallowRef(initialForm)
  const ownFiles = shallowRef<DiscordFile[]>([])
  let scope: EffectScope

  function open() {
    return scope.run(() => useFolderPreview(() => path.value, () => form.value, () => ownFiles.value, load))!
  }

  /** Lets the watcher see the change. */
  async function edit(change: Partial<FolderForm>): Promise<void> {
    form.value = {
      ...form.value,
      ...change,
    }
    await vi.advanceTimersByTimeAsync(0)
  }

  async function pause(): Promise<void> {
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
  }

  beforeEach(() => {
    vi.useFakeTimers()
    vi.resetAllMocks()
    load.mockResolvedValue(previewOf('a.mkv'))
    path.value = 'F:\\Anime'
    form.value = initialForm
    ownFiles.value = []
    scope = effectScope()
  })

  afterEach(() => {
    scope.stop()
    vi.useRealTimers()
  })

  it('previews at once when it opens, also with an empty pattern', async () => {
    form.value = { ...initialForm, nameRegex: '' }
    const { previewed, isPreviewing } = open()
    expect(load).toHaveBeenCalledExactlyOnceWith('F:\\Anime', form.value)
    expect(isPreviewing.value).toBe(true)
    await vi.advanceTimersByTimeAsync(0)
    expect(previewed.value).toEqual({ files: previewOf('a.mkv').files, line1: '{{ file }}', line2: '' })
    expect(isPreviewing.value).toBe(false)
  })

  it('previews changes once, after a pause, and ignores an older answer', async () => {
    const older = deferred<FolderPreview>()
    load.mockReturnValueOnce(older.promise)
    const { previewed, isPreviewing } = open()
    await edit({ nameRegex: '(' })
    await edit({ nameRegex: '(1)' })
    await edit({ line2: '{{ index }}' })
    older.resolve(previewOf('old.mkv'))
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS - 1)
    expect(previewed.value).toBeNull()
    expect(isPreviewing.value).toBe(true)
    expect(load).toHaveBeenCalledOnce()

    await vi.advanceTimersByTimeAsync(1)
    expect(load).toHaveBeenCalledTimes(2)
    expect(load).toHaveBeenLastCalledWith('F:\\Anime', { ...initialForm, nameRegex: '(1)', line2: '{{ index }}' })
    expect(previewed.value?.files[0]?.name).toBe('a.mkv')
    expect(isPreviewing.value).toBe(false)
  })

  it('takes only the newest of two answers that come in the wrong order', async () => {
    const older = deferred<FolderPreview>()
    const { previewed } = open()
    load.mockReturnValueOnce(older.promise)
    await edit({ line1: 'older' })
    await pause()
    load.mockResolvedValueOnce(previewOf('new.mkv'))
    await edit({ line1: 'newer' })
    await pause()
    older.resolve(previewOf('old.mkv'))
    await vi.advanceTimersByTimeAsync(0)
    expect(previewed.value?.files[0]?.name).toBe('new.mkv')
  })

  it('previews again after a change of the entry', async () => {
    open()
    const anilist = { id: 1, title: 'Anime', coverUrl: null }
    await edit({ anilist })
    await pause()
    expect(load).toHaveBeenLastCalledWith('F:\\Anime', { ...initialForm, anilist })
    await edit({ anilist: null })
    await pause()
    expect(load).toHaveBeenLastCalledWith('F:\\Anime', initialForm)
    expect(load).toHaveBeenCalledTimes(3)
  })

  it('previews again after another folder is chosen', async () => {
    open()
    path.value = 'F:\\'
    await vi.advanceTimersByTimeAsync(0)
    await pause()
    expect(load).toHaveBeenLastCalledWith('F:\\', initialForm)
    expect(load).toHaveBeenCalledTimes(2)
  })

  it('previews again after a change of the entries of files', async () => {
    const { isPreviewing } = open()
    await vi.advanceTimersByTimeAsync(0)
    const file: DiscordFile = {
      path: 'F:\\Anime\\OP.mkv',
      anilist: { id: 1, title: 'Opening', coverUrl: null },
    }
    for (const files of [
      [file],
      [
        {
          ...file,
          anilist: { ...file.anilist, title: 'Better' },
        },
      ],
      [],
    ]) {
      load.mockClear()
      ownFiles.value = files
      await vi.advanceTimersByTimeAsync(0)
      expect(isPreviewing.value).toBe(true)
      await pause()
      expect(load).toHaveBeenCalledOnce()
      expect(isPreviewing.value).toBe(false)
    }
  })

  it('does nothing when an event brings the same content in new objects', async () => {
    const anilist = { id: 1, title: 'Anime', coverUrl: null }
    const file: DiscordFile = { path: 'F:\\Anime\\OP.mkv', anilist }
    form.value = { ...initialForm, anilist }
    ownFiles.value = [file]
    const { isPreviewing } = open()
    await vi.advanceTimersByTimeAsync(0)
    ownFiles.value = [
      structuredClone(file),
    ]
    await edit({
      anilist: { ...anilist },
    })
    expect(isPreviewing.value).toBe(false)
    await pause()
    expect(load).toHaveBeenCalledOnce()
  })

  it('gives each error to its field until that field is edited', async () => {
    load.mockResolvedValue({
      ...valid,
      groups: ['type'],
      line1Error: 'bad first',
      line2Error: 'bad second',
    })
    const preview = open()
    await vi.advanceTimersByTimeAsync(0)
    expect(preview.nameRegexError.value).toBeNull()
    expect(preview.line1Error.value).toBe('bad first')
    expect(preview.line2Error.value).toBe('bad second')
    expect(preview.groups.value).toEqual(['type'])
    // Not "no files": nobody has looked.
    expect(preview.previewed.value).toBeNull()

    await edit({ line1: '{{ title }}' })
    expect(preview.line1Error.value).toBeNull()
    expect(preview.line2Error.value).toBe('bad second')

    load.mockResolvedValue({ ...valid, nameRegexError: 'bad pattern' })
    await pause()
    expect(preview.nameRegexError.value).toBe('bad pattern')
    expect(preview.line2Error.value).toBeNull()
  })

  it('keeps the error of an unreadable folder away from the fields', async () => {
    load.mockRejectedValueOnce('no such disk')
    const preview = open()
    await vi.advanceTimersByTimeAsync(0)
    expect(preview.loadError.value).toBe('no such disk')
    expect(preview.previewed.value).toBeNull()
    expect(preview.isPreviewing.value).toBe(false)
    for (const error of [preview.nameRegexError, preview.line1Error, preview.line2Error])
      expect(error.value).toBeNull()

    await edit({ line1: '{{ title }}' })
    expect(preview.loadError.value).toBeNull()
    await pause()
    expect(preview.previewed.value).not.toBeNull()
  })

  it('asks nothing more after it is closed', async () => {
    open()
    await edit({ line1: '{{ title }}' })
    scope.stop()
    await pause()
    expect(load).toHaveBeenCalledOnce()
  })
})
