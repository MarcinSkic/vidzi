import type { Filters } from '@/types/query'

/** A calendar day without time or zone — `CalendarDate` from `@internationalized/date` fits. */
export interface CalendarDay {
  year: number
  month: number
  day: number
}

/** What the filter form edits; converted to the command's `Filters` by `toFilters`. */
export interface FilterForm {
  fileNameRegex: string
  fromDay: CalendarDay | undefined
  toDay: CalendarDay | undefined
  excludeImported: boolean
}

export const EMPTY_FILTER_FORM: FilterForm = {
  fileNameRegex: '',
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

export function toFilters(form: FilterForm): Filters {
  return {
    fileNameRegex: form.fileNameRegex.trim() === ''
      ? null
      : form.fileNameRegex,
    fromDate: form.fromDay
      ? startOfLocalDayUtc(form.fromDay)
      : null,
    toDate: form.toDay
      ? endOfLocalDayUtc(form.toDay)
      : null,
    excludeImported: form.excludeImported,
  }
}
