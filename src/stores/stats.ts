import type { PaginationState, SortingState } from '@tanstack/vue-table'
import type { Filters, PageRequest } from '@/types/query'
import type { FilesPage, ScrobblesPage, TotalTime } from '@/types/scrobbles'
import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { toast } from 'vue-sonner'
import { useLiveRefresh } from '@/composables/useLiveRefresh'
import { errorMessage } from '@/lib/errors'
import { areFiltersEqual } from '@/lib/filters'
import { toSortArg } from '@/lib/tableSort'
import { checkFileNameRegex, getScrobbles, getScrobblesByFile, getTotalTime, logError } from '@/services/tauri'
import { filesSortColumnSchema, historySortColumnSchema } from '@/types/query'

export const PAGE_SIZE = 100

// The backend's defaults, shown in the headers so the sort arrow matches the data.
const DEFAULT_HISTORY_SORTING: SortingState = [
  { id: 'playedAt', desc: true },
]
const DEFAULT_FILES_SORTING: SortingState = [
  { id: 'count', desc: true },
]

function firstPage(): PaginationState {
  return { pageIndex: 0, pageSize: PAGE_SIZE }
}

function toPageRequest(pagination: PaginationState): PageRequest {
  return { pageIndex: pagination.pageIndex, pageSize: pagination.pageSize }
}

/** Everything that decides which rows are shown. */
interface StatsQuery {
  filters: Filters
  historyPagination: PaginationState
  historySorting: SortingState
  filesPagination: PaginationState
  filesSorting: SortingState
}

type Part = 'history' | 'files' | 'totalTime'
const ALL_PARTS: Part[] = ['history', 'files', 'totalTime']

/** A load whose data has not arrived yet. */
interface PendingLoad {
  query: StatsQuery
  parts: Part[]
  isUserAction: boolean
}

/** Filters + the current pages of History and Files + total time, refreshed live. */
export const useStatsStore = defineStore('stats', () => {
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
    filesSorting: DEFAULT_FILES_SORTING,
  })

  const history = ref<ScrobblesPage>({ items: [], total: 0 })
  const files = ref<FilesPage>({ items: [], total: 0 })
  const totalTime = ref<TotalTime | null>(null)

  const pendingLoads = ref(0)
  const isLoading = computed(() => pendingLoads.value > 0)
  const loadError = ref<string | null>(null)
  const fileNameRegexError = ref<string | null>(null)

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
    try {
      const [historyPage, filesPage, total] = await Promise.all([
        parts.includes('history')
          ? getScrobbles(next.filters, toPageRequest(next.historyPagination), toSortArg(next.historySorting, historySortColumnSchema.options))
          : null,
        parts.includes('files')
          ? getScrobblesByFile(next.filters, toPageRequest(next.filesPagination), toSortArg(next.filesSorting, filesSortColumnSchema.options))
          : null,
        parts.includes('totalTime')
          ? getTotalTime(next.filters)
          : null,
      ])
      if (request !== latestRequest)
        return

      pendingLoad = null
      query.value = next
      if (historyPage)
        history.value = historyPage
      if (filesPage)
        files.value = filesPage
      if (total)
        totalTime.value = total
      loadError.value = null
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

  /** An invalid regex only sets `fileNameRegexError`; the query and the data stay as they are. */
  async function applyFilters(next: Filters): Promise<void> {
    const check = ++latestCheck
    let regexError: string | null = null
    if (next.fileNameRegex) {
      try {
        regexError = await checkFileNameRegex(next.fileNameRegex)
      }
      catch (error) {
        if (check === latestCheck) {
          // It was about an earlier regex.
          fileNameRegexError.value = null
          reportFailure(error, true)
        }
        return
      }
      if (check !== latestCheck)
        return
    }
    fileNameRegexError.value = regexError
    if (regexError !== null)
      return

    // Enter or Reset without a change must not go back to the first page. After a failure the same
    // filters do load again, as a retry.
    const current = (pendingLoad?.query ?? query.value).filters
    if (loadError.value === null && areFiltersEqual(next, current))
      return

    // New filters change every list, so all of them reload, from the first page.
    await load({
      filters: next,
      historyPagination: firstPage(),
      filesPagination: firstPage(),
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
    totalTime,
    isLoading,
    loadError,
    fileNameRegexError,
    start,
    refresh,
    applyFilters,
    setHistoryPagination,
    setHistorySorting,
    setFilesPagination,
    setFilesSorting,
  }
})
