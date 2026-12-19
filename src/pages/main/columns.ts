import type { Column, ColumnDef } from '@tanstack/vue-table'
import type { GroupedByFile, ScrobbleModel } from '@/types/scrobbles'
import { h } from 'vue'
import { formatDuration, formatLocalDateTime } from '@/lib/time'
import SortableHeader from './SortableHeader.vue'

// Column ids (from `accessorKey`) are the backend's sort column names (= response field names),
// so the TanStack sorting state maps straight to the commands' `sort` argument.

function sortableHeader<TData>(label: string) {
  return ({ column }: { column: Column<TData> }) => h(SortableHeader, {
    label,
    sorted: column.getIsSorted(),
    onToggle: () => column.toggleSorting(),
  })
}

/** File names can be very long; one line, full name (or the given tooltip) on hover. */
function fileNameCell(fileName: string, tooltip = fileName) {
  return h('div', { class: 'max-w-96 truncate', title: tooltip }, fileName)
}

function durationCell(seconds: number | null) {
  return h('span', { class: 'tabular-nums' }, formatDuration(seconds))
}

export const historyColumns: ColumnDef<ScrobbleModel>[] = [
  {
    accessorKey: 'playedAt',
    header: sortableHeader('Played at'),
    cell: ({ row }) => h('span', { class: 'whitespace-nowrap tabular-nums' }, formatLocalDateTime(row.original.playedAt)),
  },
  {
    accessorKey: 'fileName',
    sortDescFirst: false,
    header: sortableHeader('File'),
    cell: ({ row }) => fileNameCell(row.original.fileName, row.original.location ?? undefined),
  },
  {
    accessorKey: 'title',
    sortDescFirst: false,
    header: sortableHeader('Title'),
    cell: ({ row }) => row.original.title ?? '',
  },
  {
    accessorKey: 'videoDuration',
    header: sortableHeader('Length'),
    cell: ({ row }) => durationCell(row.original.videoDuration),
  },
  {
    accessorKey: 'scrobbleDuration',
    header: sortableHeader('Watched'),
    cell: ({ row }) => durationCell(row.original.scrobbleDuration),
  },
  {
    id: 'inRepeat',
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
    cell: ({ row }) => fileNameCell(row.original.fileName),
  },
  {
    accessorKey: 'count',
    header: sortableHeader('Plays'),
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, row.original.count),
  },
  {
    accessorKey: 'duration',
    header: sortableHeader('Avg. length'),
    cell: ({ row }) => durationCell(row.original.duration),
  },
  {
    accessorKey: 'totalScrobbleDuration',
    header: sortableHeader('Watched total'),
    cell: ({ row }) => durationCell(row.original.totalScrobbleDuration),
  },
  {
    accessorKey: 'repeatCount',
    header: sortableHeader('Repeats'),
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, row.original.repeatCount),
  },
]
