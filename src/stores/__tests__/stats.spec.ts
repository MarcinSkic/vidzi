import type { FilesPage, FoldersPage, ScrobblesByPeriod, ScrobblesPage, TotalTime } from '@/types/scrobbles'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { toast } from 'vue-sonner'
import { endOfLocalDayUtc, startOfLocalDayUtc } from '@/lib/filters'
import { checkFileRegex, deleteScrobbles, getScrobbles, getScrobblesByFile, getScrobblesByFolder, getScrobblesByPeriod, getTotalTime, updateScrobbles } from '@/services/tauri'
import { useStatsStore } from '../stats'
import { useThumbnailsStore } from '../thumbnails'

vi.mock('@/services/tauri', () => ({
  checkFileRegex: vi.fn(),
  deleteScrobbles: vi.fn(),
  updateScrobbles: vi.fn(),
  getScrobbles: vi.fn(),
  getScrobblesByFile: vi.fn(),
  getScrobblesByFolder: vi.fn(),
  getScrobblesByPeriod: vi.fn(),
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
    days: [],
  }
}
const filesPage: FilesPage = { items: [], total: 0 }
function foldersPage(folder: string, total = 250): FoldersPage {
  return {
    items: [
      {
        folder,
        fileCount: 1,
        count: 2,
        totalScrobbleDuration: 80,
        thumbnailScrobbleId: null,
      },
    ],
    total,
    withoutFolder: 3,
  }
}
const byPeriod: ScrobblesByPeriod = {
  periods: [
    { period: '2026', count: 3, totalScrobbleDuration: 240 },
  ],
  undated: 1,
  firstDay: '2026-12-01',
}
const december = {
  fromDate: startOfLocalDayUtc({ year: 2026, month: 12, day: 1 }),
  toDate: endOfLocalDayUtc({ year: 2026, month: 12, day: 31 }),
}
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
  const stored = new Map<string, string>()

  beforeEach(() => {
    setActivePinia(createPinia())
    stored.clear()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => stored.get(key) ?? null,
      setItem: (key: string, value: string) => stored.set(key, value),
    })
    vi.mocked(checkFileRegex).mockReset().mockResolvedValue(null)
    vi.mocked(getScrobbles).mockReset().mockResolvedValue(historyPage('first'))
    vi.mocked(getScrobblesByFile).mockReset().mockResolvedValue(filesPage)
    vi.mocked(getScrobblesByFolder).mockReset().mockResolvedValue(foldersPage('F:\\Anime'))
    vi.mocked(getScrobblesByPeriod).mockReset().mockResolvedValue(byPeriod)
    vi.mocked(getTotalTime).mockReset().mockResolvedValue(totalTime)
    vi.mocked(toast.error).mockReset()
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  it('commits new filters, the first page and the data together after a successful load', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })

    vi.mocked(getScrobbles).mockResolvedValue(historyPage('filtered'))
    await stats.applyFilters({ fileRegex: 'ep' })

    expect(stats.filters).toEqual({ fileRegex: 'ep' })
    expect(stats.historyPagination.pageIndex).toBe(0)
    expect(stats.history.items[0]?.fileName).toBe('filtered')
    expect(stats.loadError).toBeNull()
  })

  it('keeps the previous filters, page and rows when the filter load fails', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })

    vi.mocked(getScrobbles).mockRejectedValue('no such table: scrobbles')
    await stats.applyFilters({ fileRegex: 'ep' })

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
    vi.mocked(checkFileRegex).mockResolvedValue('unclosed group')
    await stats.applyFilters({ fileRegex: '(' })
    // another field changes meanwhile
    await stats.applyFilters({ fileRegex: '(', excludeImported: true })

    expect(stats.fileRegexError).toBe('unclosed group')
    expect(getScrobbles).not.toHaveBeenCalled()
    expect(stats.filters).toEqual({})
    expect(stats.loadError).toBeNull()
    expect(toast.error).not.toHaveBeenCalled()

    vi.mocked(checkFileRegex).mockResolvedValue(null)
    await stats.applyFilters({ fileRegex: '()', excludeImported: true })
    expect(stats.fileRegexError).toBeNull()
    expect(stats.filters).toEqual({ fileRegex: '()', excludeImported: true })
  })

  it.each([
    ['an error', 'unclosed group'],
    ['valid', null],
  ])('ignores an older regex check that ends later: %s', async (_, olderResult) => {
    const stats = useStatsStore()
    const slow = deferred<string | null>()
    vi.mocked(checkFileRegex).mockReturnValueOnce(slow.promise)

    const older = stats.applyFilters({ fileRegex: 'old' })
    await stats.applyFilters({ fileRegex: 'new' })
    slow.resolve(olderResult)
    await older

    expect(stats.fileRegexError).toBeNull()
    expect(stats.filters).toEqual({ fileRegex: 'new' })
    expect(getScrobbles).toHaveBeenCalledTimes(1)
  })

  it('does not load unchanged filters, so the page stays', async () => {
    const stats = useStatsStore()
    // the same as the empty filters at the start
    await stats.applyFilters({
      fileRegex: null,
      fromDate: null,
      toDate: null,
      excludeImported: false,
    })
    expect(getScrobbles).not.toHaveBeenCalled()

    await stats.applyFilters({ fileRegex: 'ep' })
    await stats.setHistoryPagination({ pageIndex: 4, pageSize: 100 })
    vi.mocked(getScrobbles).mockClear()
    vi.mocked(checkFileRegex).mockResolvedValueOnce('unclosed group')
    await stats.applyFilters({ fileRegex: 'ep(' })
    await stats.applyFilters({ fileRegex: 'ep' })

    expect(getScrobbles).not.toHaveBeenCalled()
    expect(stats.historyPagination.pageIndex).toBe(4)
    expect(stats.fileRegexError).toBeNull()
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
    vi.mocked(checkFileRegex).mockResolvedValueOnce('unclosed group')
    await stats.applyFilters({ fileRegex: '(' })
    vi.mocked(checkFileRegex).mockRejectedValue('no answer')
    await stats.applyFilters({ fileRegex: 'ep' })

    expect(stats.fileRegexError).toBeNull()
    expect(stats.loadError).toBe('no answer')
    expect(toast.error).toHaveBeenCalledTimes(1)
    expect(getScrobbles).not.toHaveBeenCalled()
  })

  it('loads the periods for the new filters and keeps them with their level', async () => {
    vi.useFakeTimers({
      now: new Date(2026, 11, 30, 12),
    })
    const stats = useStatsStore()
    await stats.refresh()
    expect(getScrobblesByPeriod).toHaveBeenLastCalledWith({}, 'year')
    expect(stats.periods).toMatchObject({ ...byPeriod, filters: {}, level: 'year' })
    expect(stats.periods?.today.toString()).toBe('2026-12-30')

    await stats.applyFilters(december)
    expect(getScrobblesByPeriod).toHaveBeenLastCalledWith(december, 'day')
    expect(stats.periods).toMatchObject({ filters: december, level: 'day' })
  })

  it('keeps the previous periods when another part of the load fails', async () => {
    const stats = useStatsStore()
    await stats.refresh()
    vi.mocked(getScrobbles).mockRejectedValue('database is locked')
    await stats.applyFilters(december)

    expect(stats.periods).toMatchObject({ filters: {}, level: 'year' })
  })

  it('does not load the periods for a page or a sort', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })
    await stats.setHistorySorting([
      { id: 'title', desc: false },
    ])
    await stats.setFilesPagination({ pageIndex: 1, pageSize: 100 })
    await stats.setFilesSorting([
      { id: 'fileName', desc: false },
    ])
    expect(getScrobblesByPeriod).not.toHaveBeenCalled()
  })

  it('loads the periods of new filters also when a sort supersedes them', async () => {
    const stats = useStatsStore()
    const slow = deferred<ScrobblesByPeriod>()
    vi.mocked(getScrobblesByPeriod).mockReturnValueOnce(slow.promise)

    const filtering = stats.applyFilters(december)
    await stats.setHistorySorting([
      { id: 'title', desc: false },
    ])
    slow.resolve({ periods: [], undated: 99, firstDay: null })
    await filtering

    expect(stats.periods).toMatchObject({ filters: december, level: 'day', undated: 1 })
  })

  it.each([
    [undefined, 'plays', 'count'],
    ['stars', 'plays', 'count'],
    ['plays', 'plays', 'count'],
    ['time', 'time', 'totalScrobbleDuration'],
  ])('stored measure %s means %s, and Files start sorted by it', (value, measure, column) => {
    if (value !== undefined)
      stored.set('measure', value)
    const stats = useStatsStore()
    expect(stats.measure).toBe(measure)
    expect(stats.filesSorting).toEqual([
      { id: column, desc: true },
    ])
  })

  it('moves the sorting of Files to the new measure, in the same direction', async () => {
    const stats = useStatsStore()
    await stats.setFilesSorting([
      { id: 'count', desc: false },
    ])
    await stats.setMeasure('time')

    expect(stats.measure).toBe('time')
    expect(stored.get('measure')).toBe('time')
    expect(stats.filesSorting).toEqual([
      { id: 'totalScrobbleDuration', desc: false },
    ])
    expect(getScrobbles).not.toHaveBeenCalled()
    expect(getScrobblesByPeriod).not.toHaveBeenCalled()
  })

  it.each(['fileName', 'totalScrobbleDuration'])('does not reload Files sorted by %s when the measure becomes time', async (column) => {
    const stats = useStatsStore()
    const sorting = [
      { id: column, desc: true },
    ]
    await stats.setFilesSorting(sorting)
    await stats.setMeasure('time')

    expect(stats.measure).toBe('time')
    expect(stats.filesSorting).toEqual(sorting)
    expect(getScrobblesByFile).toHaveBeenCalledTimes(1)
  })

  it('changes the measure according to the sorting still loading', async () => {
    const stats = useStatsStore()
    const slow = deferred<FilesPage>()
    vi.mocked(getScrobblesByFile).mockReturnValueOnce(slow.promise)
    const byName = [
      { id: 'fileName', desc: false },
    ]

    const sorting = stats.setFilesSorting(byName)
    await stats.setMeasure('time')
    slow.resolve(filesPage)
    await sorting
    expect(stats.filesSorting).toEqual(byName)

    const slowCount = deferred<FilesPage>()
    vi.mocked(getScrobblesByFile).mockReturnValueOnce(slowCount.promise)
    const sortingByCount = stats.setFilesSorting([
      { id: 'count', desc: false },
    ])
    await stats.setMeasure('plays')
    await stats.setMeasure('time')
    slowCount.resolve(filesPage)
    await sortingByCount
    expect(stats.filesSorting).toEqual([
      { id: 'totalScrobbleDuration', desc: false },
    ])
  })

  it('goes to the last page when a deletion empties the one shown', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })
    vi.mocked(deleteScrobbles).mockResolvedValue(1)
    vi.mocked(getScrobbles)
      .mockResolvedValueOnce({ items: [], total: 200, days: [] })
      .mockResolvedValueOnce(historyPage('last.mkv', 200))

    expect(await stats.deleteScrobbles({ kind: 'one', id: scrobble.id }, true)).toBe(1)
    expect(stats.historyPagination.pageIndex).toBe(1)
    expect(stats.history.items[0]?.fileName).toBe('last.mkv')
    expect(stats.isLoading).toBe(false)
  })

  it('goes to the first page when nothing is left', async () => {
    const stats = useStatsStore()
    await stats.setHistoryPagination({ pageIndex: 2, pageSize: 100 })
    vi.mocked(getScrobbles).mockResolvedValue({ items: [], total: 0, days: [] })
    await stats.setFilesPagination({ pageIndex: 1, pageSize: 100 })
    await stats.refresh()

    expect(stats.historyPagination.pageIndex).toBe(0)
    expect(stats.filesPagination.pageIndex).toBe(0)
    expect(vi.mocked(getScrobbles).mock.lastCall?.[1]).toMatchObject({ pageIndex: 0 })
    expect(stats.isLoading).toBe(false)
  })

  it('reloads everything after an edit, but not after a failed one', async () => {
    const stats = useStatsStore()
    const target = { kind: 'one', id: scrobble.id } as const
    const changes = {
      fileName: 'b.mkv',
      title: null,
      location: null,
      renameInPath: false,
      updateAnilist: true,
    }
    vi.mocked(updateScrobbles).mockRejectedValueOnce('database error: locked')
    await expect(stats.editScrobbles(target, changes)).rejects.toBe('database error: locked')
    expect(getScrobbles).not.toHaveBeenCalled()
    expect(useThumbnailsStore().version).toBe(0)

    vi.mocked(updateScrobbles).mockResolvedValueOnce(1)
    vi.mocked(getScrobbles).mockResolvedValue(historyPage('b.mkv'))
    expect(await stats.editScrobbles(target, changes)).toBe(1)
    expect(updateScrobbles).toHaveBeenLastCalledWith(target, changes)
    expect(useThumbnailsStore().version).toBe(1)
    expect(stats.history.items[0]?.fileName).toBe('b.mkv')
    for (const load of [
      getScrobblesByFile,
      getScrobblesByFolder,
      getScrobblesByPeriod,
      getTotalTime,
    ])
      expect(load).toHaveBeenCalledOnce()
  })

  it.each([
    [undefined, 'fullPath'],
    ['drive', 'fullPath'],
    ['name', 'name'],
  ])('stored grouping %s means %s', async (value, grouping) => {
    if (value !== undefined)
      stored.set('folderGrouping', value)
    const stats = useStatsStore()
    expect(stats.folderGrouping).toBe(grouping)
    await stats.refresh()
    expect(getScrobblesByFolder).toHaveBeenLastCalledWith(
      {},
      grouping,
      { pageIndex: 0, pageSize: 100 },
      { column: 'count', direction: 'desc' },
    )
  })

  it('changes the grouping together with its rows, from the first page, and stores it', async () => {
    const stats = useStatsStore()
    await stats.setFoldersPagination({ pageIndex: 1, pageSize: 100 })
    const slow = deferred<FoldersPage>()
    vi.mocked(getScrobblesByFolder).mockReturnValueOnce(slow.promise)

    const grouping = stats.setFolderGrouping('name')
    expect(stats.folderGrouping).toBe('fullPath')
    slow.resolve(foldersPage('Anime'))
    await grouping
    await nextTick()

    expect(stats.folderGrouping).toBe('name')
    expect(stats.foldersPagination.pageIndex).toBe(0)
    expect(stats.folders.items[0]?.folder).toBe('Anime')
    expect(stored.get('folderGrouping')).toBe('name')
    expect(getScrobbles).not.toHaveBeenCalled()
    expect(getScrobblesByFile).not.toHaveBeenCalled()
  })

  it('keeps the grouping and the folders when loading only them fails', async () => {
    const stats = useStatsStore()
    await stats.refresh()
    vi.mocked(getScrobblesByFolder).mockRejectedValueOnce('database is locked')
    await stats.setFolderGrouping('name')
    await nextTick()

    expect(stats.folderGrouping).toBe('fullPath')
    expect(stats.folders.items[0]?.folder).toBe('F:\\Anime')
    expect(stored.has('folderGrouping')).toBe(false)
    expect(stats.loadError).toBe('database is locked')
    expect(stats.foldersError).toBeNull()
  })

  it('shows the first page of a new grouping when the pager is clicked while it loads', async () => {
    const stats = useStatsStore()
    await stats.setFoldersPagination({ pageIndex: 1, pageSize: 100 })
    const grouping = stats.setFolderGrouping('name')
    await stats.setFoldersPagination({ pageIndex: 2, pageSize: 100 })
    await grouping

    expect(stats.folderGrouping).toBe('name')
    expect(stats.foldersPagination.pageIndex).toBe(0)
  })

  it('loads the other parts also when the folders fail, until they can be loaded', async () => {
    const stats = useStatsStore()
    await stats.setFoldersPagination({ pageIndex: 1, pageSize: 100 })
    vi.mocked(getScrobblesByFolder).mockRejectedValueOnce('no such function: folder_path')
    vi.mocked(getScrobbles).mockResolvedValue(historyPage('filtered'))
    await stats.applyFilters({ excludeImported: true })

    expect(stats.filters).toEqual({ excludeImported: true })
    expect(stats.history.items[0]?.fileName).toBe('filtered')
    expect(stats.loadError).toBeNull()
    expect(stats.foldersError).toBe('no such function: folder_path')

    // not about the folders
    await stats.setHistoryPagination({ pageIndex: 1, pageSize: 100 })
    expect(stats.foldersError).not.toBeNull()

    // the same filters again, as a retry
    await stats.applyFilters({ excludeImported: true })
    expect(stats.foldersError).toBeNull()
    expect(stats.foldersPagination.pageIndex).toBe(0)
  })

  it('keeps the grouping when its folders fail together with other parts', async () => {
    const stats = useStatsStore()
    await stats.refresh()
    const slow = deferred<FoldersPage>()
    vi.mocked(getScrobblesByFolder)
      .mockReturnValueOnce(slow.promise)
      .mockRejectedValueOnce('database is locked')

    const grouping = stats.setFolderGrouping('name')
    await stats.applyFilters({ excludeImported: true })
    slow.resolve(foldersPage('Anime'))
    await grouping
    await nextTick()

    expect(vi.mocked(getScrobblesByFolder).mock.lastCall?.[1]).toBe('name')
    expect(stats.filters).toEqual({ excludeImported: true })
    expect(stats.foldersError).toBe('database is locked')
    expect(stats.folderGrouping).toBe('fullPath')
    expect(stored.has('folderGrouping')).toBe(false)

    // and can be chosen again
    await stats.setFolderGrouping('name')
    await nextTick()
    expect(stats.foldersError).toBeNull()
    expect(stats.folderGrouping).toBe('name')
    expect(stored.get('folderGrouping')).toBe('name')
  })

  it('goes to the last page of folders when the one shown is gone', async () => {
    const stats = useStatsStore()
    await stats.setFoldersPagination({ pageIndex: 2, pageSize: 100 })
    vi.mocked(getScrobblesByFolder)
      .mockResolvedValueOnce({ items: [], total: 150, withoutFolder: 0 })
      .mockResolvedValueOnce(foldersPage('last', 150))
    await stats.refresh()

    expect(stats.foldersPagination.pageIndex).toBe(1)
    expect(stats.folders.items[0]?.folder).toBe('last')
  })

  it('moves the sorting of Files and Folders to the new measure in one load', async () => {
    const stats = useStatsStore()
    await stats.setFoldersSorting([
      { id: 'count', desc: false },
    ])
    vi.mocked(getScrobblesByFolder).mockClear()
    const slow = deferred<FilesPage>()
    vi.mocked(getScrobblesByFile).mockReturnValueOnce(slow.promise)
    const change = stats.setMeasure('time')
    await nextTick()
    // Neither is shown before the other.
    expect(stats.foldersSorting[0]?.id).toBe('count')
    slow.resolve(filesPage)
    await change

    expect(stats.filesSorting).toEqual([
      { id: 'totalScrobbleDuration', desc: true },
    ])
    expect(stats.foldersSorting).toEqual([
      { id: 'totalScrobbleDuration', desc: false },
    ])
    expect(getScrobblesByFile).toHaveBeenCalledOnce()
    expect(getScrobblesByFolder).toHaveBeenCalledOnce()
  })

  it('does not reload Folders sorted by something else when the measure changes', async () => {
    const stats = useStatsStore()
    await stats.setFoldersSorting([
      { id: 'fileCount', desc: true },
    ])
    await stats.setMeasure('time')
    expect(stats.foldersSorting[0]?.id).toBe('fileCount')
    expect(getScrobblesByFolder).toHaveBeenCalledOnce()
  })

  it('loads nothing when the deletion failed', async () => {
    const stats = useStatsStore()
    vi.mocked(deleteScrobbles).mockRejectedValue('database error: locked')
    await expect(stats.deleteScrobbles({ kind: 'one', id: scrobble.id }, true)).rejects.toBe('database error: locked')
    expect(getScrobbles).not.toHaveBeenCalled()
  })
})
