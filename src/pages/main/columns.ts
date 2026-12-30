import type { Column, ColumnDef, RowData } from '@tanstack/vue-table'
import type { Measure } from '@/lib/measure'
import type { GroupedByFile, ScrobbleModel } from '@/types/scrobbles'
import { h } from 'vue'
import { formatMeasure, MEASURE_COLUMN } from '@/lib/measure'
import { formatDuration, formatLocalDateTime } from '@/lib/time'
import SortableHeader from './SortableHeader.vue'
import ValueBar from './ValueBar.vue'

declare module '@tanstack/vue-table' {
  // An interface can only be extended with the same type parameters, though they are not used here.
  // eslint-disable-next-line unused-imports/no-unused-vars
  interface ColumnMeta<TData extends RowData, TValue> {
    /** Tailwind width of the column; those without one share the rest of the table equally. */
    widthClass?: string
  }
}

// Column ids (from `accessorKey`) are the backend's sort column names (= response field names),
// so the TanStack sorting state maps straight to the commands' `sort` argument.

function sortableHeader<TData>(label: string) {
  return ({ column }: { column: Column<TData> }) => h(SortableHeader, {
    label,
    sorted: column.getIsSorted(),
    onToggle: () => column.toggleSorting(),
  })
}

/** Names can be very long; one line, full text (or the given tooltip) on hover. */
function truncatedCell(text: string, tooltip = text) {
  return h('div', { class: 'truncate', title: tooltip }, text)
}

function durationCell(seconds: number | null) {
  return h('span', { class: 'tabular-nums' }, formatDuration(seconds))
}

/** `-my-1`: the bar is higher than a line of text, but the rows stay as high as in History. */
function measureCell(file: GroupedByFile, measure: Measure, share: number) {
  const value = file[MEASURE_COLUMN[measure]]
  return h(ValueBar, { class: '-my-1 h-7 leading-7', share }, () => formatMeasure(value, measure))
}

export const historyColumns: ColumnDef<ScrobbleModel>[] = [
  {
    accessorKey: 'playedAt',
    meta: { widthClass: 'w-42' },
    header: sortableHeader('Played at'),
    cell: ({ row }) => h('span', { class: 'whitespace-nowrap tabular-nums' }, formatLocalDateTime(row.original.playedAt)),
  },
  {
    accessorKey: 'fileName',
    sortDescFirst: false,
    header: sortableHeader('File'),
    cell: ({ row }) => truncatedCell(row.original.fileName, row.original.location ?? undefined),
  },
  {
    accessorKey: 'title',
    sortDescFirst: false,
    header: sortableHeader('Title'),
    cell: ({ row }) => truncatedCell(row.original.title ?? ''),
  },
  {
    accessorKey: 'videoDuration',
    meta: { widthClass: 'w-26' },
    header: sortableHeader('Length'),
    cell: ({ row }) => durationCell(row.original.videoDuration),
  },
  {
    accessorKey: 'scrobbleDuration',
    meta: { widthClass: 'w-28' },
    header: sortableHeader('Watched'),
    cell: ({ row }) => durationCell(row.original.scrobbleDuration),
  },
  {
    id: 'inRepeat',
    meta: { widthClass: 'w-19' },
    header: 'Repeat',
    enableSorting: false,
    cell: ({ row }) => (row.original.inRepeat ? 'Yes' : ''),
  },
]

const plainFilesColumns: ColumnDef<GroupedByFile>[] = [
  {
    accessorKey: 'fileName',
    sortDescFirst: false,
    header: sortableHeader('File'),
    cell: ({ row }) => truncatedCell(row.original.fileName),
  },
  {
    accessorKey: 'count',
    meta: { widthClass: 'w-32' },
    header: sortableHeader('Plays'),
    cell: ({ row }) => measureCell(row.original, 'plays', 0),
  },
  {
    accessorKey: 'duration',
    meta: { widthClass: 'w-32' },
    header: sortableHeader('Avg. length'),
    cell: ({ row }) => durationCell(row.original.duration),
  },
  {
    accessorKey: 'totalScrobbleDuration',
    meta: { widthClass: 'w-40' },
    header: sortableHeader('Watched total'),
    cell: ({ row }) => measureCell(row.original, 'time', 0),
  },
  {
    accessorKey: 'repeatCount',
    meta: { widthClass: 'w-28' },
    header: sortableHeader('Repeats'),
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, row.original.repeatCount),
  },
]

/**
 * The columns of Files, with bars in the one of the measure; the longest belongs to the largest
 * value among `files` (the page). Only that cell is replaced: new header functions would make Vue
 * create the headers again, and the one just clicked would lose the focus.
 */
export function filesColumns(measure: Measure, files: GroupedByFile[]): ColumnDef<GroupedByFile>[] {
  const field = MEASURE_COLUMN[measure]
  // At least 1, so a page of zeros does not divide by zero.
  const largest = Math.max(1, ...files.map(file => file[field]))
  return plainFilesColumns.map(column => 'accessorKey' in column && column.accessorKey === field
    ? {
        ...column,
        cell: ({ row }) => measureCell(row.original, measure, row.original[field] / largest),
      }
    : column)
}
