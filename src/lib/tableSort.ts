import type { SortingState } from '@tanstack/vue-table'

export interface SortArg<C extends string> {
  column: C
  direction: 'asc' | 'desc'
}

/**
 * The TanStack sorting state as the commands' `sort` argument. Tables sort by one column; an
 * empty state or a column the backend does not know gives `null` (= the backend's default).
 */
export function toSortArg<C extends string>(sorting: SortingState, columns: readonly C[]): SortArg<C> | null {
  const first = sorting[0]
  if (!first)
    return null

  const column = columns.find(known => known === first.id)
  if (column === undefined)
    return null

  return {
    column,
    direction: first.desc ? 'desc' : 'asc',
  }
}
