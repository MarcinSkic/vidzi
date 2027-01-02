import type { Column, ColumnDef, RowData } from '@tanstack/vue-table'
import type { VNode } from 'vue'
import type { Measure } from '@/lib/measure'
import type { GroupedByFile, GroupedByFolder, ScrobbleModel } from '@/types/scrobbles'
import { h } from 'vue'
import { formatMeasure, MEASURE_COLUMN } from '@/lib/measure'
import { formatDuration, formatLocalDateTime } from '@/lib/time'
import FolderPath from './FolderPath.vue'
import RowThumbnail from './RowThumbnail.vue'
import { thumbnailIdOf } from './scrobbleDisplay'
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

/**
 * A name with the picture of this scrobble, or with an empty place when it is `null`. `rowKey` is the
 * same as in `DataTable`.
 */
function cellWithThumbnail(rowKey: string, scrobbleId: string | null, name: VNode) {
  return h('div', { class: 'flex items-center gap-3' }, [
    h(RowThumbnail, { rowKey, scrobbleId }),
    h('div', { class: 'min-w-0 flex-1' }, [name]),
  ])
}

const FILE_NAME_ACTION = 'Show in History'

/** Looks like the other names; `max-w-full` and not `w-full`, so only the name itself can be clicked. */
function fileNameButton(fileName: string, onClick: () => void) {
  return h('button', {
    'type': 'button',
    'class': 'block max-w-full cursor-pointer truncate rounded-sm text-left hover:underline focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none',
    'title': `${fileName}\n${FILE_NAME_ACTION}`,
    'aria-description': FILE_NAME_ACTION,
    onClick,
  }, fileName)
}

function durationCell(seconds: number | null) {
  return h('span', { class: 'tabular-nums' }, formatDuration(seconds))
}

/** What a row needs to have a bar. */
type MeasuredRow = Record<typeof MEASURE_COLUMN[Measure], number>

/** `-my-1`: the bar is higher than a line of text, but the rows stay as high as in History. */
function measureCell(row: MeasuredRow, measure: Measure, share: number) {
  const value = row[MEASURE_COLUMN[measure]]
  return h(ValueBar, { class: '-my-1 h-7 leading-7', share }, () => formatMeasure(value, measure))
}

/**
 * The columns with bars in the one of the measure; the longest belongs to the largest value among
 * `rows` (the page). Only that cell is replaced: new functions of the headers and names would make Vue
 * create them again with every refresh, and the focused one would lose the focus.
 */
function withBars<TRow extends MeasuredRow>(columns: ColumnDef<TRow>[], measure: Measure, rows: TRow[]): ColumnDef<TRow>[] {
  const field = MEASURE_COLUMN[measure]
  // At least 1, so a page of zeros does not divide by zero.
  const largest = Math.max(1, ...rows.map(row => row[field]))
  return columns.map(column => 'accessorKey' in column && column.accessorKey === field
    ? {
        ...column,
        cell: ({ row }) => measureCell(row.original, measure, row.original[field] / largest),
      }
    : column)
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
    cell: ({ row }) => cellWithThumbnail(
      row.original.id,
      thumbnailIdOf(row.original),
      truncatedCell(row.original.fileName, row.original.location ?? undefined),
    ),
  },
  {
    accessorKey: 'title',
    // Less than an equal share: the column of the names also has the pictures.
    meta: { widthClass: 'w-1/6 wide:w-1/5' },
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

/** Makes the columns of Files. To be called once, as the function of the names has to stay (see `withBars`). */
export function createFilesColumns(onFileNameClick: (fileName: string) => void) {
  const columns = plainFilesColumns.map((column): ColumnDef<GroupedByFile> => 'accessorKey' in column && column.accessorKey === 'fileName'
    ? {
        ...column,
        cell: ({ row }) => cellWithThumbnail(
          row.original.fileName,
          row.original.thumbnailScrobbleId,
          fileNameButton(row.original.fileName, () => onFileNameClick(row.original.fileName)),
        ),
      }
    : column)

  return (measure: Measure, files: GroupedByFile[]) => withBars(columns, measure, files)
}

const plainFoldersColumns: ColumnDef<GroupedByFolder>[] = [
  {
    accessorKey: 'folder',
    sortDescFirst: false,
    header: sortableHeader('Folder'),
    cell: ({ row }) => cellWithThumbnail(
      row.original.folder,
      row.original.thumbnailScrobbleId,
      h(FolderPath, { path: row.original.folder }),
    ),
  },
  {
    accessorKey: 'count',
    meta: { widthClass: 'w-32' },
    header: sortableHeader('Plays'),
    cell: ({ row }) => measureCell(row.original, 'plays', 0),
  },
  {
    accessorKey: 'totalScrobbleDuration',
    meta: { widthClass: 'w-40' },
    header: sortableHeader('Watched total'),
    cell: ({ row }) => measureCell(row.original, 'time', 0),
  },
  {
    accessorKey: 'fileCount',
    meta: { widthClass: 'w-28' },
    header: sortableHeader('Files'),
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, row.original.fileCount.toLocaleString('en')),
  },
]

export function foldersColumns(measure: Measure, folders: GroupedByFolder[]): ColumnDef<GroupedByFolder>[] {
  return withBars(plainFoldersColumns, measure, folders)
}
