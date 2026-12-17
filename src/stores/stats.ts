import type { PaginationState, SortingState } from '@tanstack/vue-table'
import type { Filters, PageRequest } from '@/types/query'
import type { FilesPage, ScrobblesPage, TotalTime } from '@/types/scrobbles'
import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { toast } from 'vue-sonner'
import { useLiveRefresh } from '@/composables/useLiveRefresh'
import { errorMessage } from '@/lib/errors'
import { toSortArg } from '@/lib/tableSort'
import { getScrobbles, getScrobblesByFile, getTotalTime, logError } from '@/services/tauri'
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

  // Every load gets a number and only the latest one may change the state, so a slow older
  // response (fast paging) can neither overwrite newer data nor report a stale error.
  let latestRequest = 0

  async function load(changes: Partial<StatsQuery>, parts: Part[], isUserAction: boolean): Promise<void> {
    const next: StatsQuery = {
      ...query.value,
      ...changes,
    }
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
      const message = errorMessage(error)
      loadError.value = message
      logError(`Loading statistics failed: ${message}`)
      // Background refreshes only log and show `loadError` — a toast every few seconds is noise.
      if (isUserAction)
        toast.error(message)
    }
    finally {
      pendingLoads.value--
    }
  }

  async function refresh(): Promise<void> {
    await load({}, ALL_PARTS, true)
  }

  async function applyFilters(next: Filters): Promise<void> {
    // New filters change every list, so all of them reload, from the first page.
    await load({
      filters: next,
      historyPagination: firstPage(),
      filesPagination: firstPage(),
    }, ALL_PARTS, true)
  }

  async function setHistoryPagination(next: PaginationState): Promise<void> {
    await load({ historyPagination: next }, ['history'], true)
  }

  async function setHistorySorting(next: SortingState): Promise<void> {
    await load({
      historySorting: next,
      historyPagination: firstPage(),
    }, ['history'], true)
  }

  async function setFilesPagination(next: PaginationState): Promise<void> {
    await load({ filesPagination: next }, ['files'], true)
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
    start,
    refresh,
    applyFilters,
    setHistoryPagination,
    setHistorySorting,
    setFilesPagination,
    setFilesSorting,
  }
})
