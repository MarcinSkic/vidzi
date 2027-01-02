<script setup lang="ts" generic="TData">
import type { ColumnDef, PaginationState, SortingState } from '@tanstack/vue-table'
import { FlexRender, functionalUpdate, getCoreRowModel, useVueTable } from '@tanstack/vue-table'
import { computed, ref, shallowRef } from 'vue'
import { Button } from '@/components/ui/button'
import { ContextMenu, ContextMenuContent, ContextMenuTrigger } from '@/components/ui/context-menu'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { groupHeadings } from './rowGroups'

// shadcn-vue "Data Table" pattern with paging and sorting done by the backend: the table only
// renders the current page and turns header / pager clicks into new state for the store.
const props = defineProps<{
  columns: ColumnDef<TData>[]
  data: TData[]
  total: number
  pagination: PaginationState
  sorting: SortingState
  isLoading: boolean
  /** Plural noun for the row counter, e.g. "scrobbles". */
  rowsLabel: string
  /** The group of a row; a heading is shown above the first row of each group. */
  groupLabel?: (row: TData) => string
  /** What the heading says at its right end; `null` = nothing. */
  groupSummary?: (row: TData) => string | null
  /**
   * What a row is still known by after a refresh; no two rows may have the same. A row that only moved
   * keeps its elements, so its picture is not loaded again.
   */
  rowKey: (row: TData) => string
}>()

const emit = defineEmits<{
  'update:pagination': [value: PaginationState]
  'update:sorting': [value: SortingState]
}>()

const slots = defineSlots<{
  /** The items of the menu under the right button; without them the rows have no menu. */
  rowMenu?: (props: { row: TData }) => unknown
}>()

const table = useVueTable({
  get data() { return props.data },
  get columns() { return props.columns },
  get rowCount() { return props.total },
  state: {
    get pagination() { return props.pagination },
    get sorting() { return props.sorting },
  },
  onPaginationChange: updater => emit('update:pagination', functionalUpdate(updater, props.pagination)),
  onSortingChange: updater => emit('update:sorting', functionalUpdate(updater, props.sorting)),
  manualPagination: true,
  manualSorting: true,
  enableMultiSort: false,
  // Without a sort the backend falls back to its default order; keep the arrow on a real column.
  enableSortingRemoval: false,
  getRowId: row => props.rowKey(row),
  getCoreRowModel: getCoreRowModel(),
})

const pageCount = computed(() => Math.max(1, table.getPageCount()))
const headings = computed(() => props.groupLabel
  ? groupHeadings(props.data, props.groupLabel)
  : [])

const isMenuOpen = ref(false)
/**
 * The row that the menu was opened for. One menu for the whole table, with its own copy: the rows
 * change while it is open, and an action must not reach another one.
 */
const menuRow = shallowRef<TData | null>(null)

function isRowOfOpenMenu(row: TData): boolean {
  if (!isMenuOpen.value || menuRow.value === null)
    return false
  return props.rowKey(row) === props.rowKey(menuRow.value)
}

/**
 * On touch and pen the trigger opens the menu by its own timer, which starts here. A mouse opens it
 * only through `contextmenu`, so its other clicks must not change the row.
 */
function onRowPointerDown(event: PointerEvent, row: TData): void {
  if (event.pointerType === 'mouse')
    return
  // This press closes the open menu; its row stays until then.
  if (isMenuOpen.value)
    refuseLongPress(event)
  else
    menuRow.value = row
}

/** The trigger starts no timer for a press that is already handled. */
function refuseLongPress(event: PointerEvent): void {
  if (event.pointerType !== 'mouse')
    event.preventDefault()
}
</script>

<template>
  <div class="flex flex-col gap-2">
    <div class="rounded-md border">
      <!-- Fixed layout: long names are cut instead of making the table wider than the window. -->
      <Table class="table-fixed">
        <TableHeader>
          <TableRow v-for="headerGroup in table.getHeaderGroups()" :key="headerGroup.id">
            <TableHead
              v-for="header in headerGroup.headers"
              :key="header.id"
              class="px-3"
              :class="header.column.columnDef.meta?.widthClass"
            >
              <FlexRender
                v-if="!header.isPlaceholder"
                :render="header.column.columnDef.header"
                :props="header.getContext()"
              />
            </TableHead>
          </TableRow>
        </TableHeader>
        <ContextMenu v-model:open="isMenuOpen">
          <ContextMenuTrigger as-child :disabled="!slots.rowMenu">
            <TableBody>
              <template v-if="table.getRowModel().rows.length > 0">
                <template v-for="row in table.getRowModel().rows" :key="row.id">
                  <!-- `stop`: these rows are inside the trigger, but have no menu. -->
                  <TableRow
                    v-if="headings[row.index]"
                    class="bg-muted hover:bg-muted"
                    @contextmenu.stop="isMenuOpen = false"
                    @pointerdown="refuseLongPress"
                  >
                    <TableCell :colspan="columns.length" class="px-3 py-2 font-semibold">
                      <div class="flex flex-wrap justify-between gap-x-4">
                        <span>{{ headings[row.index] }}</span>
                        <span v-if="groupSummary?.(row.original)" class="font-normal text-muted-foreground tabular-nums">
                          {{ groupSummary(row.original) }}
                        </span>
                      </div>
                    </TableCell>
                  </TableRow>
                  <!-- `selected` marks the row of the open menu. -->
                  <TableRow
                    :data-state="isRowOfOpenMenu(row.original) ? 'selected' : undefined"
                    @contextmenu="menuRow = row.original"
                    @pointerdown="onRowPointerDown($event, row.original)"
                  >
                    <TableCell v-for="cell in row.getVisibleCells()" :key="cell.id" class="px-3">
                      <FlexRender :render="cell.column.columnDef.cell" :props="cell.getContext()" />
                    </TableCell>
                  </TableRow>
                </template>
              </template>
              <TableRow v-else @contextmenu.stop="isMenuOpen = false" @pointerdown="refuseLongPress">
                <TableCell :colspan="columns.length" class="h-24 text-center text-muted-foreground">
                  {{ isLoading ? 'Loading…' : 'No results.' }}
                </TableCell>
              </TableRow>
            </TableBody>
          </ContextMenuTrigger>
          <ContextMenuContent>
            <slot v-if="menuRow !== null" name="rowMenu" :row="menuRow" />
          </ContextMenuContent>
        </ContextMenu>
      </Table>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-2 text-sm text-muted-foreground">
      <span>{{ total.toLocaleString('en') }} {{ rowsLabel }}</span>
      <div class="flex items-center gap-2">
        <span>Page {{ pagination.pageIndex + 1 }} of {{ pageCount }}</span>
        <Button variant="outline" size="sm" :disabled="!table.getCanPreviousPage()" @click="table.setPageIndex(0)">
          First
        </Button>
        <Button variant="outline" size="sm" :disabled="!table.getCanPreviousPage()" @click="table.previousPage()">
          Previous
        </Button>
        <Button variant="outline" size="sm" :disabled="!table.getCanNextPage()" @click="table.nextPage()">
          Next
        </Button>
        <Button variant="outline" size="sm" :disabled="!table.getCanNextPage()" @click="table.setPageIndex(pageCount - 1)">
          Last
        </Button>
      </div>
    </div>
  </div>
</template>
