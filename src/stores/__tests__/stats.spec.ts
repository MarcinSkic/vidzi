import type { FilesPage, ScrobblesPage, TotalTime } from '@/types/scrobbles'
import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { toast } from 'vue-sonner'
import { getScrobbles, getScrobblesByFile, getTotalTime } from '@/services/tauri'
import { useStatsStore } from '../stats'

vi.mock('@/services/tauri', () => ({
  getScrobbles: vi.fn(),
  getScrobblesByFile: vi.fn(),
  getTotalTime: vi.fn(),
  logError: vi.fn(),
  isWindowVisible: vi.fn(),
  onScrobblesChanged: vi.fn(),
  onWindowFocused: vi.fn(),
}))
vi.mock('vue-sonner', () => ({
  toast: {
    error: vi.fn(),
  },
}))

const scrobble = {
  id: '3f2b8c1e-5d4a-4b6f-9c7e-1a2b3c4d5e6f',
  fileName: 'a.mkv',
  title: null,
  inRepeat: false,
  videoDuration: 100,
  scrobbleDuration: 80,
  playedAt: '2026-12-01T12:15:01.192Z',
  createdAt: '2026-12-01T12:15:01.192Z',
  source: null,
  location: null,
  live: null,
  player: null,
}

function historyPage(fileName: string, total = 250): ScrobblesPage {
  return {
    items: [
      { ...scrobble, fileName },
    ],
    total,
  }
}
const filesPage: FilesPage = { items: [], total: 0 }
const totalTime: TotalTime = { totalVideoDuration: 100, totalScrobbleDuration: 80 }

/** A promise the test resolves by hand, to control the order of responses. */
function deferred<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

describe('stats store', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.mocked(getScrobbles).mockReset().mockResolvedValue(historyPage('first'))
    vi.mocked(getScrobblesByFile).mockReset().mockResolvedValue(filesPage)
    vi.mocked(getTotalTime).mockReset().mockResolvedValue(totalTime)
    vi.mocked(toast.error).mockReset()
  })

  it('commits new filters, the first page and the data together after a successful load', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })

    vi.mocked(getScrobbles).mockResolvedValue(historyPage('filtered'))
    await stats.applyFilters({ fileNameRegex: 'ep' })

    expect(stats.filters).toEqual({ fileNameRegex: 'ep' })
    expect(stats.historyPagination.pageIndex).toBe(0)
    expect(stats.history.items[0]?.fileName).toBe('filtered')
    expect(stats.loadError).toBeNull()
  })

  it('keeps the previous filters, page and rows when the filter load fails', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })

    vi.mocked(getScrobbles).mockRejectedValue('regex parse error: look-around is not supported')
    await stats.applyFilters({ fileNameRegex: '(?=x)' })

    expect(stats.filters).toEqual({})
    expect(stats.historyPagination.pageIndex).toBe(1)
    expect(stats.history.items[0]?.fileName).toBe('first')
    expect(stats.loadError).toBe('regex parse error: look-around is not supported')
    expect(toast.error).toHaveBeenCalledTimes(1)

    // The bad filter is not stuck: the next page change uses the old filters again.
    vi.mocked(getScrobbles).mockResolvedValue(historyPage('page 3'))
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })
    expect(vi.mocked(getScrobbles).mock.lastCall?.[0]).toEqual({})
    expect(stats.loadError).toBeNull()
  })

  it('keeps the previous page when a page load fails', async () => {
    const stats = useStatsStore()
    vi.mocked(getScrobbles).mockRejectedValue('database is locked')

    await stats.setHistoryPagination({ pageIndex: 4, pageSize: 100 })

    expect(stats.historyPagination.pageIndex).toBe(0)
    expect(stats.loadError).toBe('database is locked')
  })

  it('applies only the latest of overlapping loads', async () => {
    const stats = useStatsStore()
    const slow = deferred<ScrobblesPage>()
    vi.mocked(getScrobbles)
      .mockReturnValueOnce(slow.promise)
      .mockResolvedValueOnce(historyPage('page 3'))

    const older = stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })
    slow.resolve(historyPage('page 2'))
    await older

    expect(stats.historyPagination.pageIndex).toBe(2)
    expect(stats.history.items[0]?.fileName).toBe('page 3')
  })

  it('does not report an error of a superseded load', async () => {
    const stats = useStatsStore()
    const failing = deferred<ScrobblesPage>()
    vi.mocked(getScrobbles)
      .mockReturnValueOnce(failing.promise.then(() => Promise.reject(new Error('old failure'))))
      .mockResolvedValueOnce(historyPage('page 3'))

    const older = stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })
    failing.resolve(historyPage('ignored'))
    await older

    expect(stats.loadError).toBeNull()
    expect(toast.error).not.toHaveBeenCalled()
  })
})
