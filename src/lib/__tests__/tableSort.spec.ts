import { describe, expect, it } from 'vitest'
import { filesSortColumnSchema, historySortColumnSchema } from '@/types/query'
import { toSortArg } from '../tableSort'

const historyColumns = historySortColumnSchema.options

describe('toSortArg', () => {
  it('maps the first sorted column and its direction', () => {
    expect(toSortArg([
      { id: 'playedAt', desc: true },
    ], historyColumns)).toEqual({ column: 'playedAt', direction: 'desc' })
    expect(toSortArg([
      { id: 'fileName', desc: false },
    ], historyColumns)).toEqual({ column: 'fileName', direction: 'asc' })
  })

  it('gives null for no sorting (backend default)', () => {
    expect(toSortArg([], historyColumns)).toBeNull()
  })

  it('gives null for a column the backend does not sort by', () => {
    expect(toSortArg([
      { id: 'inRepeat', desc: false },
    ], historyColumns)).toBeNull()
    expect(toSortArg([
      { id: 'count', desc: true },
    ], historyColumns)).toBeNull()
  })

  it('uses only the first entry of a multi-sort state', () => {
    const sorting = [
      { id: 'count', desc: false },
      { id: 'fileName', desc: true },
    ]
    expect(toSortArg(sorting, filesSortColumnSchema.options)).toEqual({ column: 'count', direction: 'asc' })
  })
})
