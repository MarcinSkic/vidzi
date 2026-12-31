import type { EffectScope } from 'vue'
import type { EpisodePreview } from '@/types/discord'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { useEpisodePreview } from '../useEpisodePreview'
import { TYPING_PAUSE_MS } from '../useFiltersForm'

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

describe('useEpisodePreview', () => {
  const load = vi.fn<(regex: string) => Promise<EpisodePreview>>()
  let scope: EffectScope

  function open() {
    return scope.run(() => useEpisodePreview('E(\\d+)', load))!
  }

  beforeEach(() => {
    vi.useFakeTimers()
    vi.resetAllMocks()
    load.mockResolvedValue(previewOf('a.mkv'))
    scope = effectScope()
  })

  afterEach(() => {
    scope.stop()
    vi.useRealTimers()
  })

  it('previews a typed pattern once, after a pause, and ignores an older answer', async () => {
    const older = deferred<EpisodePreview>()
    load.mockReturnValueOnce(older.promise)
    const form = open()
    void form.loadPreview()
    form.typeRegex('(')
    form.typeRegex('(1)')
    older.resolve(previewOf('old.mkv'))
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS - 1)
    expect(form.preview.value).toBeNull()
    expect(form.isPreviewing.value).toBe(true)

    await vi.advanceTimersByTimeAsync(1)
    expect(load).toHaveBeenCalledTimes(2)
    expect(load).toHaveBeenLastCalledWith('(1)')
    expect(form.preview.value).toEqual(previewOf('a.mkv'))
    expect(form.isPreviewing.value).toBe(false)
  })

  it('clears the error of a pattern once it is edited, and asks nothing about an empty one', async () => {
    const form = open()
    load.mockRejectedValue('bad pattern')
    form.typeRegex('(')
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
    expect(form.previewError.value).toBe('bad pattern')

    form.typeRegex('(1')
    expect(form.previewError.value).toBeNull()
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
    expect(form.previewError.value).toBe('bad pattern')

    load.mockClear()
    form.setRegex('')
    expect(form.previewError.value).toBeNull()
    expect(form.isPreviewing.value).toBe(false)
    expect(load).not.toHaveBeenCalled()
  })

  it('asks nothing more after it is closed', async () => {
    open().typeRegex('(1)')
    scope.stop()
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS)
    expect(load).not.toHaveBeenCalled()
  })
})
