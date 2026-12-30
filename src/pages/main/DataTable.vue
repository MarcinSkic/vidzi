<script setup lang="ts" generic="TData">
import type { ColumnDef, PaginationState, SortingState } from '@tanstack/vue-table'
import { FlexRender, functionalUpdate, getCoreRowModel, useVueTable } from '@tanstack/vue-table'
import { computed } from 'vue'
import { Button } from '@/components/ui/button'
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
}>()

const emit = defineEmits<{
  'update:pagination': [value: PaginationState]
  'update:sorting': [value: SortingState]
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
  getCoreRowModel: getCoreRowModel(),
})

const pageCount = computed(() => Math.max(1, table.getPageCount()))
const headings = computed(() => props.groupLabel
  ? groupHeadings(props.data, props.groupLabel)
  : [])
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
        <TableBody>
          <template v-if="table.getRowModel().rows.length > 0">
            <template v-for="row in table.getRowModel().rows" :key="row.id">
              <TableRow v-if="headings[row.index]" class="bg-muted hover:bg-muted">
                <TableCell :colspan="columns.length" class="px-3 py-2 font-semibold">
                  {{ headings[row.index] }}
                </TableCell>
              </TableRow>
              <TableRow>
                <TableCell v-for="cell in row.getVisibleCells()" :key="cell.id" class="px-3">
                  <FlexRender :render="cell.column.columnDef.cell" :props="cell.getContext()" />
                </TableCell>
              </TableRow>
            </template>
          </template>
          <TableRow v-else>
            <TableCell :colspan="columns.length" class="h-24 text-center text-muted-foreground">
              {{ isLoading ? 'Loading…' : 'No results.' }}
            </TableCell>
          </TableRow>
        </TableBody>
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
