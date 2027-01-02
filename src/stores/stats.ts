import type { CalendarDate } from '@internationalized/date'
import type { PaginationState, SortingState } from '@tanstack/vue-table'
import type { Measure } from '@/lib/measure'
import type { Filters, FolderGrouping, PageRequest, Period, ScrobbleChanges, ScrobbleTarget } from '@/types/query'
import type { FilesPage, FoldersPage, ScrobblesByPeriod, ScrobblesPage, TotalTime } from '@/types/scrobbles'
import { getLocalTimeZone, today } from '@internationalized/date'
import { defineStore } from 'pinia'
import { computed, ref, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { useLiveRefresh } from '@/composables/useLiveRefresh'
import { errorMessage } from '@/lib/errors'
import { areFiltersEqual } from '@/lib/filters'
import { MEASURE_COLUMN, measureSchema } from '@/lib/measure'
import { chartRange, periodLevel } from '@/lib/periods'
import { readStored, writeStored } from '@/lib/storage'
import { toSortArg } from '@/lib/tableSort'
import { checkFileRegex, deleteScrobbles as deleteSaved, getScrobbles, getScrobblesByFile, getScrobblesByFolder, getScrobblesByPeriod, getTotalTime, logError, updateScrobbles } from '@/services/tauri'
import { filesSortColumnSchema, folderGroupingSchema, foldersSortColumnSchema, historySortColumnSchema } from '@/types/query'
import { useThumbnailsStore } from './thumbnails'

export const PAGE_SIZE = 100

const MEASURE_STORAGE_KEY = 'measure'
const FOLDER_GROUPING_STORAGE_KEY = 'folderGrouping'

// The backend's default, shown in the header so the sort arrow matches the data.
const DEFAULT_HISTORY_SORTING: SortingState = [
  { id: 'playedAt', desc: true },
]

function firstPage(): PaginationState {
  return { pageIndex: 0, pageSize: PAGE_SIZE }
}

function toPageRequest(pagination: PaginationState): PageRequest {
  return { pageIndex: pagination.pageIndex, pageSize: pagination.pageSize }
}

/**
 * The last page when the loaded one is past the end, e.g. after its only row was deleted; `null`
 * when the page is fine. An empty list has only the first page.
 */
function lastPageIfPastEnd(pagination: PaginationState, page: { items: unknown[], total: number }): PaginationState | null {
  if (page.items.length > 0 || pagination.pageIndex === 0)
    return null
  return {
    ...pagination,
    pageIndex: Math.max(0, Math.ceil(page.total / pagination.pageSize) - 1),
  }
}

/** A sorting by the other measure changed to this one; `null` when it is sorted by anything else. */
function sortingByMeasure(sorting: SortingState, measure: Measure): SortingState | null {
  const sorted = sorting[0]
  const column = MEASURE_COLUMN[measure]
  const isSortedByOtherMeasure = sorted !== undefined
    && sorted.id !== column
    && Object.values<string>(MEASURE_COLUMN).includes(sorted.id)
  return isSortedByOtherMeasure
    ? [
        { id: column, desc: sorted.desc },
      ]
    : null
}

/** Everything that decides which rows are shown. */
interface StatsQuery {
  filters: Filters
  historyPagination: PaginationState
  historySorting: SortingState
  filesPagination: PaginationState
  filesSorting: SortingState
  folderGrouping: FolderGrouping
  foldersPagination: PaginationState
  foldersSorting: SortingState
}

/** The data of the chart and what it was loaded for, so the bars always match their labels. */
export interface LoadedPeriods extends ScrobblesByPeriod {
  filters: Filters
  level: Period
  /** The local day of the load; the chart ends with it. */
  today: CalendarDate
}

type Part = 'history' | 'files' | 'folders' | 'totalTime' | 'periods'
const ALL_PARTS: Part[] = [
  'history',
  'files',
  'folders',
  'totalTime',
  'periods',
]

/** A load whose data has not arrived yet. */
interface PendingLoad {
  query: StatsQuery
  parts: Part[]
  isUserAction: boolean
}

/** One of them is `null`. */
interface FoldersResult {
  page: FoldersPage | null
  error: string | null
}

/** Filters + the current pages of History, Files and Folders + total time + the chart, refreshed live. */
export const useStatsStore = defineStore('stats', () => {
  /** What the bars in Files, in Folders and in the chart show. */
  const measure = ref<Measure>(measureSchema.catch('plays').parse(readStored(MEASURE_STORAGE_KEY)))

  /**
   * The query the shown data was loaded with. A change is committed together with its data, only
   * after the load succeeded — a failing filter (e.g. an invalid regex) or page leaves both the
   * previous query and the previous rows in place, so "Page N of M" always matches the rows.
   */
  const query = ref<StatsQuery>({
    filters: {},
    historyPagination: firstPage(),
    historySorting: DEFAULT_HISTORY_SORTING,
    filesPagination: firstPage(),
    filesSorting: [
      { id: MEASURE_COLUMN[measure.value], desc: true },
    ],
    folderGrouping: folderGroupingSchema.catch('fullPath').parse(readStored(FOLDER_GROUPING_STORAGE_KEY)),
    foldersPagination: firstPage(),
    foldersSorting: [
      { id: MEASURE_COLUMN[measure.value], desc: true },
    ],
  })
  // Only once its rows are shown, so a choice that could not be loaded does not come back later.
  watch(() => query.value.folderGrouping, grouping => writeStored(FOLDER_GROUPING_STORAGE_KEY, grouping))

  const history = ref<ScrobblesPage>({ items: [], total: 0, days: [] })
  const files = ref<FilesPage>({ items: [], total: 0 })
  const folders = ref<FoldersPage>({ items: [], total: 0, withoutFolder: 0 })
  /** Why `folders` are not those of the query; the other parts were loaded without them. */
  const foldersError = ref<string | null>(null)
  const totalTime = ref<TotalTime | null>(null)
  // Shallow, because `ref` would lose the type of `CalendarDate`.
  const periods = shallowRef<LoadedPeriods | null>(null)

  const pendingLoads = ref(0)
  const isLoading = computed(() => pendingLoads.value > 0)
  const loadError = ref<string | null>(null)
  const fileRegexError = ref<string | null>(null)

  // Every load gets a number and only the latest one may change the state, so a slow older
  // response (fast paging) can neither overwrite newer data nor report a stale error.
  let latestRequest = 0
  /** What the latest load is loading; `null` once it has succeeded or failed. */
  let pendingLoad: PendingLoad | null = null

  // The same for the checks of the regex, which come before the loads.
  let latestCheck = 0

  function reportFailure(error: unknown, isUserAction: boolean): void {
    const message = errorMessage(error)
    loadError.value = message
    logError(`Loading statistics failed: ${message}`)
    // Background refreshes only log and show `loadError` — a toast every few seconds is noise.
    if (isUserAction)
      toast.error(message)
  }

  /**
   * A failure of Folders must not hold back the other parts. Only when nothing else is loaded does it
   * reject, and then the previous folders stay, as with any other list.
   */
  async function loadFolders(next: StatsQuery, isOnlyPart: boolean): Promise<FoldersResult> {
    try {
      const page = await getScrobblesByFolder(
        next.filters,
        next.folderGrouping,
        toPageRequest(next.foldersPagination),
        toSortArg(next.foldersSorting, foldersSortColumnSchema.options),
      )
      return { page, error: null }
    }
    catch (error) {
      if (isOnlyPart)
        throw error
      return {
        page: null,
        error: errorMessage(error),
      }
    }
  }

  async function load(changes: Partial<StatsQuery>, changedParts: Part[], isChangeByUser: boolean): Promise<void> {
    // A load still in flight is superseded, so this one takes over its changes and its parts.
    // Otherwise e.g. a sort clicked while new filters load would bring the old filters back.
    const superseded = pendingLoad
    const next: StatsQuery = {
      ...(superseded?.query ?? query.value),
      ...changes,
    }
    const parts = ALL_PARTS.filter(part => changedParts.includes(part) || superseded?.parts.includes(part))
    const isUserAction = isChangeByUser || (superseded?.isUserAction ?? false)
    pendingLoad = { query: next, parts, isUserAction }
    const request = ++latestRequest
    pendingLoads.value++
    const localToday = today(getLocalTimeZone())
    const level = periodLevel(chartRange(next.filters, localToday))
    try {
      const [historyPage, filesPage, foldersResult, total, byPeriod] = await Promise.all([
        parts.includes('history')
          ? getScrobbles(next.filters, toPageRequest(next.historyPagination), toSortArg(next.historySorting, historySortColumnSchema.options))
          : null,
        parts.includes('files')
          ? getScrobblesByFile(next.filters, toPageRequest(next.filesPagination), toSortArg(next.filesSorting, filesSortColumnSchema.options))
          : null,
        parts.includes('folders')
          ? loadFolders(next, parts.length === 1)
          : null,
        parts.includes('totalTime')
          ? getTotalTime(next.filters)
          : null,
        parts.includes('periods')
          ? getScrobblesByPeriod(next.filters, level)
          : null,
      ])
      if (request !== latestRequest)
        return

      pendingLoad = null
      // Without its rows a new grouping is neither shown in the switch nor stored.
      query.value = foldersResult && foldersResult.error !== null
        ? { ...next, folderGrouping: query.value.folderGrouping }
        : next
      if (historyPage)
        history.value = historyPage
      if (filesPage)
        files.value = filesPage
      if (foldersResult) {
        foldersError.value = foldersResult.error
        if (foldersResult.page)
          folders.value = foldersResult.page
        if (foldersResult.error !== null)
          logError(`Loading folders failed: ${foldersResult.error}`)
      }
      if (total)
        totalTime.value = total
      if (byPeriod) {
        periods.value = {
          ...byPeriod,
          filters: next.filters,
          level,
          today: localToday,
        }
      }
      loadError.value = null

      const historyPagination = historyPage && lastPageIfPastEnd(next.historyPagination, historyPage)
      const filesPagination = filesPage && lastPageIfPastEnd(next.filesPagination, filesPage)
      const foldersPagination = foldersResult?.page && lastPageIfPastEnd(next.foldersPagination, foldersResult.page)
      if (historyPagination || filesPagination || foldersPagination) {
        await load({
          ...(historyPagination && { historyPagination }),
          ...(filesPagination && { filesPagination }),
          ...(foldersPagination && { foldersPagination }),
        }, ['history', 'files', 'folders'], isUserAction)
      }
    }
    catch (error) {
      if (request !== latestRequest)
        return
      pendingLoad = null
      reportFailure(error, isUserAction)
    }
    finally {
      pendingLoads.value--
    }
  }

  async function refresh(): Promise<void> {
    await load({}, ALL_PARTS, true)
  }

  // Both reload at once: the live refresh can come a few seconds later. They reject only when the
  // change itself failed; a failed reload is reported like any other.

  /** Resolves with the number of changed scrobbles. */
  async function editScrobbles(target: ScrobbleTarget, changes: ScrobbleChanges): Promise<number> {
    const count = await updateScrobbles(target, changes)
    // With another path the same scrobble has another picture.
    useThumbnailsStore().reloadAll()
    await refresh()
    return count
  }

  /** Resolves with the number of deleted scrobbles. */
  async function deleteScrobbles(target: ScrobbleTarget, deleteAnilist: boolean): Promise<number> {
    const count = await deleteSaved(target, deleteAnilist)
    await refresh()
    return count
  }

  /** An invalid regex only sets `fileRegexError`; the query and the data stay as they are. */
  async function applyFilters(next: Filters): Promise<void> {
    const check = ++latestCheck
    let regexError: string | null = null
    if (next.fileRegex) {
      try {
        regexError = await checkFileRegex(next.fileRegex)
      }
      catch (error) {
        if (check === latestCheck) {
          // It was about an earlier regex.
          fileRegexError.value = null
          reportFailure(error, true)
        }
        return
      }
      if (check !== latestCheck)
        return
    }
    fileRegexError.value = regexError
    if (regexError !== null)
      return

    // Enter or Reset without a change must not go back to the first page. After a failure the same
    // filters do load again, as a retry.
    const current = (pendingLoad?.query ?? query.value).filters
    if (loadError.value === null && foldersError.value === null && areFiltersEqual(next, current))
      return

    // New filters change every list, so all of them reload, from the first page.
    await load({
      filters: next,
      historyPagination: firstPage(),
      filesPagination: firstPage(),
      foldersPagination: firstPage(),
    }, ALL_PARTS, true)
  }

  /**
   * The page to load after a click in the pager. While new filters load, the pager still belongs
   * to the old list, and its page number may not exist in the new one.
   */
  function pageToLoad(clicked: PaginationState): PaginationState {
    const areFiltersChanging = pendingLoad !== null && pendingLoad.query.filters !== query.value.filters
    return areFiltersChanging
      ? firstPage()
      : clicked
  }

  async function setHistoryPagination(next: PaginationState): Promise<void> {
    await load({
      historyPagination: pageToLoad(next),
    }, ['history'], true)
  }

  async function setHistorySorting(next: SortingState): Promise<void> {
    await load({
      historySorting: next,
      historyPagination: firstPage(),
    }, ['history'], true)
  }

  async function setFilesPagination(next: PaginationState): Promise<void> {
    await load({
      filesPagination: pageToLoad(next),
    }, ['files'], true)
  }

  async function setFilesSorting(next: SortingState): Promise<void> {
    await load({
      filesSorting: next,
      filesPagination: firstPage(),
    }, ['files'], true)
  }

  async function setFoldersPagination(next: PaginationState): Promise<void> {
    // As with new filters: the pager still belongs to the folders grouped the old way.
    const isGroupingChanging = pendingLoad !== null && pendingLoad.query.folderGrouping !== query.value.folderGrouping
    await load({
      foldersPagination: isGroupingChanging
        ? firstPage()
        : pageToLoad(next),
    }, ['folders'], true)
  }

  async function setFoldersSorting(next: SortingState): Promise<void> {
    await load({
      foldersSorting: next,
      foldersPagination: firstPage(),
    }, ['folders'], true)
  }

  async function setFolderGrouping(next: FolderGrouping): Promise<void> {
    await load({
      folderGrouping: next,
      foldersPagination: firstPage(),
    }, ['folders'], true)
  }

  /** Files and Folders sorted by one measure become sorted by the other; any other sorting stays. */
  async function setMeasure(next: Measure): Promise<void> {
    if (next === measure.value)
      return
    measure.value = next
    writeStored(MEASURE_STORAGE_KEY, next)

    // A sort still loading is the one the user sees next, so it decides.
    const current = pendingLoad?.query ?? query.value
    const filesSorting = sortingByMeasure(current.filesSorting, next)
    const foldersSorting = sortingByMeasure(current.foldersSorting, next)
    const parts: Part[] = []
    if (filesSorting)
      parts.push('files')
    if (foldersSorting)
      parts.push('folders')
    if (parts.length === 0)
      return
    await load({
      ...(filesSorting && {
        filesSorting,
        filesPagination: firstPage(),
      }),
      ...(foldersSorting && {
        foldersSorting,
        foldersPagination: firstPage(),
      }),
    }, parts, true)
  }

  const liveRefresh = useLiveRefresh({
    refetch: () => load({}, ALL_PARTS, false),
    isBusy: () => isLoading.value,
  })

  async function start(): Promise<void> {
    await liveRefresh.start()
    await load({}, ALL_PARTS, false)
  }

  return {
    filters: computed(() => query.value.filters),
    history,
    historyPagination: computed(() => query.value.historyPagination),
    historySorting: computed(() => query.value.historySorting),
    files,
    filesPagination: computed(() => query.value.filesPagination),
    filesSorting: computed(() => query.value.filesSorting),
    folders,
    foldersError,
    folderGrouping: computed(() => query.value.folderGrouping),
    foldersPagination: computed(() => query.value.foldersPagination),
    foldersSorting: computed(() => query.value.foldersSorting),
    totalTime,
    periods,
    measure,
    isLoading,
    loadError,
    fileRegexError,
    start,
    refresh,
    editScrobbles,
    deleteScrobbles,
    applyFilters,
    setHistoryPagination,
    setHistorySorting,
    setFilesPagination,
    setFilesSorting,
    setFoldersPagination,
    setFoldersSorting,
    setFolderGrouping,
    setMeasure,
  }
})
