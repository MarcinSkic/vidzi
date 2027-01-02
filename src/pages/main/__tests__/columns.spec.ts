import type { CellContext, ColumnDef } from '@tanstack/vue-table'
import type { VNode } from 'vue'
import type { GroupedByFile, GroupedByFolder } from '@/types/scrobbles'
import { describe, expect, it, vi } from 'vitest'
import { createFilesColumns, foldersColumns } from '../columns'
import RowThumbnail from '../RowThumbnail.vue'

const file: GroupedByFile = {
  fileName: 'a.mkv',
  duration: 90,
  totalScrobbleDuration: 180,
  repeatCount: 0,
  count: 2,
  thumbnailScrobbleId: '3f2b8c1e-5d4a-4b6f-9c7e-1a2b3c4d5e6f',
}

/** The cell of a name: its picture and the name itself. */
function partsOf(cell: VNode) {
  const [thumbnail, box] = cell.children as [VNode, VNode]
  const [name] = box.children as [VNode]
  return { thumbnail, name }
}

function cellOf(columns: ColumnDef<GroupedByFile>[], key: keyof GroupedByFile) {
  const column = columns.find(item => 'accessorKey' in item && item.accessorKey === key)
  if (typeof column?.cell !== 'function')
    throw new TypeError(`No cell of ${key}`)
  return column.cell
}

describe('foldersColumns', () => {
  const folders: GroupedByFolder[] = [
    {
      folder: 'F:\\Anime',
      fileCount: 2,
      count: 4,
      totalScrobbleDuration: 50,
      thumbnailScrobbleId: null,
    },
    {
      folder: 'F:\\Music',
      fileCount: 1,
      count: 1,
      totalScrobbleDuration: 200,
      thumbnailScrobbleId: null,
    },
  ]

  it.each([
    [
      'plays',
      'count',
      [1, 0.25],
    ],
    [
      'time',
      'totalScrobbleDuration',
      [0.25, 1],
    ],
  ] as const)('draws the bars of %s in the column %s, the longest for the largest value', (measure, key, shares) => {
    const column = foldersColumns(measure, folders).find(item => 'accessorKey' in item && item.accessorKey === key)
    const { cell } = column ?? {}
    if (typeof cell !== 'function')
      throw new TypeError(`No cell of ${key}`)
    const bars: VNode[] = folders.map(folder => cell({
      row: { original: folder },
    } as CellContext<GroupedByFolder, unknown>))
    expect(bars.map(bar => bar.props?.share)).toEqual(shares)
  })
})

describe('createFilesColumns', () => {
  it('makes the name a button that gives the name of its row', () => {
    const onFileNameClick = vi.fn<(fileName: string) => void>()
    const cell = cellOf(createFilesColumns(onFileNameClick)('plays', [file]), 'fileName')
    // Only the part of the context that the cell reads.
    const { thumbnail, name: button } = partsOf(cell({
      row: { original: file },
    } as CellContext<GroupedByFile, unknown>))
    expect(thumbnail.type).toBe(RowThumbnail)
    expect(thumbnail.props).toMatchObject({ rowKey: 'a.mkv', scrobbleId: file.thumbnailScrobbleId })
    expect(button.type).toBe('button')
    expect(button.props?.title).toBe('a.mkv\nShow in History')
    button.props?.onClick()
    expect(onFileNameClick).toHaveBeenCalledExactlyOnceWith('a.mkv')
  })

  it('keeps the function of the names after a refresh, so a focused one is not created again', () => {
    const filesColumns = createFilesColumns(() => {})
    const before = filesColumns('plays', [file])
    const after = filesColumns('time', [
      { ...file, count: 3 },
    ])
    expect(cellOf(after, 'fileName')).toBe(cellOf(before, 'fileName'))
  })
})
