import type { FilesPage, ScrobblesPage, TotalTime } from '@/types/scrobbles'
import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { toast } from 'vue-sonner'
import { checkFileNameRegex, getScrobbles, getScrobblesByFile, getTotalTime } from '@/services/tauri'
import { useStatsStore } from '../stats'

vi.mock('@/services/tauri', () => ({
  checkFileNameRegex: vi.fn(),
  getScrobbles: vi.fn(),
  getScrobblesByFile: vi.fn(),
  getTotalTime: vi.fn(),
  logError: vi.fn(),
  isWindowVisible: vi.fn(),
  onScrobblesChanged: vi.fn(),
  onWindowFocused: vi.fn(),
  onWindowShown: vi.fn(),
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
    vi.mocked(checkFileNameRegex).mockReset().mockResolvedValue(null)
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

    vi.mocked(getScrobbles).mockRejectedValue('no such table: scrobbles')
    await stats.applyFilters({ fileNameRegex: 'ep' })

    expect(stats.filters).toEqual({})
    expect(stats.historyPagination.pageIndex).toBe(1)
    expect(stats.history.items[0]?.fileName).toBe('first')
    expect(stats.loadError).toBe('no such table: scrobbles')
    expect(toast.error).toHaveBeenCalledTimes(1)

    // The failed filter is not stuck: the next page change uses the old filters again.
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

  it('keeps new filters when sorting changes while they load, and reloads all they change', async () => {
    const stats = useStatsStore()
    const slow = deferred<ScrobblesPage>()
    vi.mocked(getScrobbles)
      .mockReturnValueOnce(slow.promise)
      .mockResolvedValueOnce(historyPage('filtered and sorted'))
    vi.mocked(getTotalTime)
      .mockResolvedValueOnce({ ...totalTime, totalVideoDuration: 1 })
      .mockResolvedValueOnce({ ...totalTime, totalVideoDuration: 2 })

    const filtering = stats.applyFilters({ excludeImported: true })
    await stats.setHistorySorting([
      { id: 'title', desc: false },
    ])
    slow.resolve(historyPage('only filtered'))
    await filtering

    expect(stats.filters).toEqual({ excludeImported: true })
    expect(stats.historySorting).toEqual([
      { id: 'title', desc: false },
    ])
    expect(stats.history.items[0]?.fileName).toBe('filtered and sorted')
    expect(getScrobblesByFile).toHaveBeenCalledTimes(2)
    expect(vi.mocked(getScrobblesByFile).mock.lastCall?.[0]).toEqual({ excludeImported: true })
    expect(stats.totalTime?.totalVideoDuration).toBe(2)
  })

  it('shows the first page of new filters when the pager is clicked while they load', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })

    const filtering = stats.applyFilters({ excludeImported: true })
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })
    await filtering

    expect(stats.filters).toEqual({ excludeImported: true })
    expect(stats.historyPagination.pageIndex).toBe(0)
  })

  it('drops everything in flight when the newest load fails', async () => {
    const stats = useStatsStore()
    const slow = deferred<ScrobblesPage>()
    vi.mocked(getScrobbles)
      .mockReturnValueOnce(slow.promise)
      .mockRejectedValueOnce('database is locked')

    const filtering = stats.applyFilters({ excludeImported: true })
    await stats.setHistorySorting([
      { id: 'title', desc: false },
    ])
    slow.resolve(historyPage('filtered'))
    await filtering
    expect(stats.filters).toEqual({})
    expect(stats.historySorting).toEqual([
      { id: 'playedAt', desc: true },
    ])
    expect(toast.error).toHaveBeenCalledTimes(1)

    vi.mocked(getScrobblesByFile).mockClear()
    await stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })
    expect(vi.mocked(getScrobbles).mock.lastCall?.[0]).toEqual({})
    // nor are the other parts of the failed load loaded again
    expect(getScrobblesByFile).not.toHaveBeenCalled()
  })

  it('shows an invalid regex without loading, until it is valid', async () => {
    const stats = useStatsStore()
    vi.mocked(checkFileNameRegex).mockResolvedValue('unclosed group')
    await stats.applyFilters({ fileNameRegex: '(' })
    // another field changes meanwhile
    await stats.applyFilters({ fileNameRegex: '(', excludeImported: true })

    expect(stats.fileNameRegexError).toBe('unclosed group')
    expect(getScrobbles).not.toHaveBeenCalled()
    expect(stats.filters).toEqual({})
    expect(stats.loadError).toBeNull()
    expect(toast.error).not.toHaveBeenCalled()

    vi.mocked(checkFileNameRegex).mockResolvedValue(null)
    await stats.applyFilters({ fileNameRegex: '()', excludeImported: true })
    expect(stats.fileNameRegexError).toBeNull()
    expect(stats.filters).toEqual({ fileNameRegex: '()', excludeImported: true })
  })

  it.each([
    ['an error', 'unclosed group'],
    ['valid', null],
  ])('ignores an older regex check that ends later: %s', async (_, olderResult) => {
    const stats = useStatsStore()
    const slow = deferred<string | null>()
    vi.mocked(checkFileNameRegex).mockReturnValueOnce(slow.promise)

    const older = stats.applyFilters({ fileNameRegex: 'old' })
    await stats.applyFilters({ fileNameRegex: 'new' })
    slow.resolve(olderResult)
    await older

    expect(stats.fileNameRegexError).toBeNull()
    expect(stats.filters).toEqual({ fileNameRegex: 'new' })
    expect(getScrobbles).toHaveBeenCalledTimes(1)
  })

  it('does not load unchanged filters, so the page stays', async () => {
    const stats = useStatsStore()
    // the same as the empty filters at the start
    await stats.applyFilters({
      fileNameRegex: null,
      fromDate: null,
      toDate: null,
      excludeImported: false,
    })
    expect(getScrobbles).not.toHaveBeenCalled()

    await stats.applyFilters({ fileNameRegex: 'ep' })
    await stats.setHistoryPagination({ pageIndex: 4, pageSize: 100 })
    vi.mocked(getScrobbles).mockClear()
    vi.mocked(checkFileNameRegex).mockResolvedValueOnce('unclosed group')
    await stats.applyFilters({ fileNameRegex: 'ep(' })
    await stats.applyFilters({ fileNameRegex: 'ep' })

    expect(getScrobbles).not.toHaveBeenCalled()
    expect(stats.historyPagination.pageIndex).toBe(4)
    expect(stats.fileNameRegexError).toBeNull()
  })

  it('loads unchanged filters again after a failure', async () => {
    const stats = useStatsStore()
    vi.mocked(getScrobbles).mockRejectedValueOnce('database is locked')
    await stats.refresh()
    expect(stats.loadError).toBe('database is locked')

    await stats.applyFilters({})
    expect(getScrobbles).toHaveBeenCalledTimes(2)
    expect(stats.loadError).toBeNull()
  })

  it('compares filters with those in flight, not with the shown ones', async () => {
    const stats = useStatsStore()
    const slow = deferred<ScrobblesPage>()
    vi.mocked(getScrobbles).mockReturnValueOnce(slow.promise)

    const filtering = stats.applyFilters({ excludeImported: true })
    await stats.applyFilters({ excludeImported: true })
    expect(getScrobbles).toHaveBeenCalledTimes(1)

    await stats.applyFilters({})
    slow.resolve(historyPage('filtered'))
    await filtering
    expect(getScrobbles).toHaveBeenCalledTimes(2)
    expect(stats.filters).toEqual({})
    expect(stats.history.items[0]?.fileName).toBe('first')
  })

  it('reports a check that could not be done', async () => {
    const stats = useStatsStore()
    vi.mocked(checkFileNameRegex).mockResolvedValueOnce('unclosed group')
    await stats.applyFilters({ fileNameRegex: '(' })
    vi.mocked(checkFileNameRegex).mockRejectedValue('no answer')
    await stats.applyFilters({ fileNameRegex: 'ep' })

    expect(stats.fileNameRegexError).toBeNull()
    expect(stats.loadError).toBe('no answer')
    expect(toast.error).toHaveBeenCalledTimes(1)
    expect(getScrobbles).not.toHaveBeenCalled()
  })
})
