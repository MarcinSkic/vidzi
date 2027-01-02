import type { Filters } from '@/types/query'

/** A calendar day without time or zone — `CalendarDate` from `@internationalized/date` fits. */
export interface CalendarDay {
  year: number
  month: number
  day: number
}

/** What the filter form edits; converted to the command's `Filters` by `toFilters`. */
export interface FilterForm {
  fileRegex: string
  fromDay: CalendarDay | undefined
  toDay: CalendarDay | undefined
  excludeImported: boolean
}

export const EMPTY_FILTER_FORM: FilterForm = {
  fileRegex: '',
  fromDay: undefined,
  toDay: undefined,
  excludeImported: false,
}

/** Local midnight at the start of the day, as UTC RFC 3339. */
export function startOfLocalDayUtc(day: CalendarDay): string {
  return new Date(day.year, day.month - 1, day.day, 0, 0, 0, 0).toISOString()
}

/** The last millisecond of the local day, as UTC RFC 3339 (the backend compares with `<=`). */
export function endOfLocalDayUtc(day: CalendarDay): string {
  return new Date(day.year, day.month - 1, day.day, 23, 59, 59, 999).toISOString()
}

/** Whether both select the same rows; a missing field is the same as an empty one. */
export function areFiltersEqual(a: Filters, b: Filters): boolean {
  return (a.fileRegex ?? null) === (b.fileRegex ?? null)
    && (a.fromDate ?? null) === (b.fromDate ?? null)
    && (a.toDate ?? null) === (b.toDate ?? null)
    && (a.excludeImported ?? false) === (b.excludeImported ?? false)
}

/**
 * The text as a pattern that matches exactly it. The same characters as `regex::escape` in Rust, which
 * runs the filter; that crate rejects a backslash before a letter with no special meaning.
 */
export function escapeForRegex(text: string): string {
  return text.replace(/[\\.+*?()|[\]{}^$#&\-~]/g, String.raw`\$&`)
}

export function toFilters(form: FilterForm): Filters {
  return {
    fileRegex: form.fileRegex.trim() === ''
      ? null
      : form.fileRegex,
    fromDate: form.fromDay
      ? startOfLocalDayUtc(form.fromDay)
      : null,
    toDate: form.toDay
      ? endOfLocalDayUtc(form.toDay)
      : null,
    excludeImported: form.excludeImported,
  }
}
