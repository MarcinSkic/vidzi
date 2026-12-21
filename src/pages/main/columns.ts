import type { Column, ColumnDef, RowData } from '@tanstack/vue-table'
import type { GroupedByFile, ScrobbleModel } from '@/types/scrobbles'
import { h } from 'vue'
import { formatDuration, formatLocalDateTime } from '@/lib/time'
import SortableHeader from './SortableHeader.vue'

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

export const filesColumns: ColumnDef<GroupedByFile>[] = [
  {
    accessorKey: 'fileName',
    sortDescFirst: false,
    header: sortableHeader('File'),
    cell: ({ row }) => truncatedCell(row.original.fileName),
  },
  {
    accessorKey: 'count',
    meta: { widthClass: 'w-24' },
    header: sortableHeader('Plays'),
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, row.original.count),
  },
  {
    accessorKey: 'duration',
    meta: { widthClass: 'w-32' },
    header: sortableHeader('Avg. length'),
    cell: ({ row }) => durationCell(row.original.duration),
  },
  {
    accessorKey: 'totalScrobbleDuration',
    meta: { widthClass: 'w-38' },
    header: sortableHeader('Watched total'),
    cell: ({ row }) => durationCell(row.original.totalScrobbleDuration),
  },
  {
    accessorKey: 'repeatCount',
    meta: { widthClass: 'w-28' },
    header: sortableHeader('Repeats'),
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, row.original.repeatCount),
  },
]
