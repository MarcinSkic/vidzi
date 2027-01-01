import type { Filters, Period } from '@/types/query'
import type { PeriodStats } from '@/types/scrobbles'
import { CalendarDate, endOfMonth, endOfYear, parseDate, startOfMonth, startOfYear } from '@internationalized/date'

// The chart's ranges of local days and the periods (bars) in them. The current day is always an
// argument, so all of this can be tested.

/** Local days, both ends included. */
export interface DayRange {
  from: CalendarDate
  to: CalendarDate
}

/** The days selected by the filters. */
export type ChartRange
  = | {
    kind: 'all'
    /** `null` = no limit. */
    to: CalendarDate | null
  }
  | DayRange & {
    /** A whole calendar year, a whole calendar month or any other days. */
    kind: 'year' | 'month' | 'days'
    /** The filters have no last day; `to` is today. */
    isOpenEnded: boolean
  }

export interface PeriodBar extends PeriodStats {
  /** Short, for the axis: "2026", "Dec 2026" or "Wed 30". */
  label: string
  /** The name of `days`, e.g. "December 2026". */
  name: string
  /** The part of the period inside the range; as a filter it gives exactly the bar's scrobbles. */
  days: DayRange
}

export interface HigherRange {
  label: string
  /** `null` = everything. */
  days: DayRange | null
}

const ALL_LABEL = 'All years'
const LONGEST_MONTH = 31
const LONGEST_YEAR = 366

const PERIOD_KEY_LENGTH: Record<Period, number> = {
  year: 'YYYY'.length,
  month: 'YYYY-MM'.length,
  day: 'YYYY-MM-DD'.length,
}

// A `CalendarDate` has no zone; it is formatted as its midnight in UTC.
const longMonthFormat = new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' })
const shortMonthFormat = new Intl.DateTimeFormat('en-US', { month: 'short', year: 'numeric', timeZone: 'UTC' })
const weekdayFormat = new Intl.DateTimeFormat('en-US', { weekday: 'short', timeZone: 'UTC' })

function format(day: CalendarDate, formatter: Intl.DateTimeFormat): string {
  return formatter.format(day.toDate('UTC'))
}

function toLocalDay(isoUtc: string | null | undefined): CalendarDate | null {
  if (!isoUtc)
    return null
  const date = new Date(isoUtc)
  return Number.isNaN(date.getTime())
    ? null
    : new CalendarDate(date.getFullYear(), date.getMonth() + 1, date.getDate())
}

function earlier(a: CalendarDate, b: CalendarDate): CalendarDate {
  return a.compare(b) <= 0
    ? a
    : b
}

function later(a: CalendarDate, b: CalendarDate): CalendarDate {
  return a.compare(b) >= 0
    ? a
    : b
}

function countDays({ from, to }: DayRange): number {
  // At least one, also when the days are given in the wrong order.
  return Math.max(1, to.calendar.toJulianDay(to) - from.calendar.toJulianDay(from) + 1)
}

function rangeKind({ from, to }: DayRange): 'year' | 'month' | 'days' {
  if (from.compare(startOfYear(from)) === 0 && to.compare(endOfYear(from)) === 0)
    return 'year'
  if (from.compare(startOfMonth(from)) === 0 && to.compare(endOfMonth(from)) === 0)
    return 'month'
  return 'days'
}

export function chartRange(filters: Filters, today: CalendarDate): ChartRange {
  const from = toLocalDay(filters.fromDate)
  const to = toLocalDay(filters.toDate)
  if (from === null)
    return { kind: 'all', to }

  // `later`: the first day can be in the future.
  const days = { from, to: to ?? later(from, today) }
  return {
    ...days,
    kind: rangeKind(days),
    isOpenEnded: to === null,
  }
}

/** What one bar stands for. A whole year always gives months and a whole month days. */
export function periodLevel(range: ChartRange): Period {
  if (range.kind === 'all')
    return 'year'
  const dayCount = countDays(range)
  if (dayCount > LONGEST_YEAR)
    return 'year'
  return dayCount > LONGEST_MONTH
    ? 'month'
    : 'day'
}

function daysLabel(days: DayRange): string {
  switch (rangeKind(days)) {
    case 'year':
      return periodKey(days.from, 'year')
    case 'month':
      return format(days.from, longMonthFormat)
    case 'days':
      return days.from.compare(days.to) === 0
        ? days.from.toString()
        : `${days.from.toString()} – ${days.to.toString()}`
  }
}

export function rangeLabel(range: ChartRange): string {
  if (range.kind !== 'all')
    return daysLabel(range)
  return range.to
    ? `Until ${range.to.toString()}`
    : ALL_LABEL
}

/** The range before (-1) or after (1), as long as this one; `null` when there is none to go to. */
export function shiftRange(range: ChartRange, step: -1 | 1, today: CalendarDate): DayRange | null {
  if (range.kind === 'all')
    return null

  const shifted = shiftDays(range, range.kind, step)
  return shifted.from.compare(today) > 0
    ? null
    : shifted
}

/** What `shiftRange` does, for its button: "Back by a month", "Forward by 14 days". */
export function shiftLabel(range: ChartRange, step: -1 | 1): string {
  if (range.kind === 'all') {
    return step < 0
      ? 'Previous period'
      : 'Next period'
  }
  return `${step < 0
    ? 'Back'
    : 'Forward'} by ${rangeLength(range, range.kind)}`
}

function rangeLength(days: DayRange, kind: 'year' | 'month' | 'days'): string {
  if (kind !== 'days')
    return `a ${kind}`
  const dayCount = countDays(days)
  return dayCount === 1
    ? 'a day'
    : `${dayCount} days`
}

function shiftDays(days: DayRange, kind: 'year' | 'month' | 'days', step: -1 | 1): DayRange {
  switch (kind) {
    case 'year': {
      const from = days.from.add({ years: step })
      return {
        from,
        to: endOfYear(from),
      }
    }
    case 'month': {
      const from = days.from.add({ months: step })
      return {
        from,
        to: endOfMonth(from),
      }
    }
    case 'days': {
      const offset = { days: step * countDays(days) }
      return {
        from: days.from.add(offset),
        to: days.to.add(offset),
      }
    }
  }
}

/** Days → their month → its year → everything; `null` when everything is already shown. */
export function higherRange(range: ChartRange): HigherRange | null {
  if (range.kind === 'all') {
    return range.to
      ? { label: ALL_LABEL, days: null }
      : null
  }

  if (range.kind === 'month') {
    return higherDays({
      from: startOfYear(range.from),
      to: endOfYear(range.from),
    })
  }
  if (range.kind === 'days' && countDays(range) <= LONGEST_MONTH) {
    return higherDays({
      from: startOfMonth(range.from),
      to: endOfMonth(range.from),
    })
  }
  return { label: ALL_LABEL, days: null }
}

function higherDays(days: DayRange): HigherRange {
  return {
    label: daysLabel(days),
    days,
  }
}

/** The period of a day as the backend writes it. */
function periodKey(day: CalendarDate, level: Period): string {
  return day.toString().slice(0, PERIOD_KEY_LENGTH[level])
}

function periodStart(key: string): CalendarDate {
  // Fills in the missing month and day: `2026` → `2026-01-01`.
  return parseDate(`${key}-01-01`.slice(0, PERIOD_KEY_LENGTH.day))
}

function periodEnd(start: CalendarDate, level: Period): CalendarDate {
  switch (level) {
    case 'year':
      return endOfYear(start)
    case 'month':
      return endOfMonth(start)
    case 'day':
      return start
  }
}

/**
 * How many days an average per day is counted over: all of the range, but none after today. Without a
 * first day in the filters, from `firstDay`, the day of the first scrobble. `null` when there is no
 * average to show: no such day, a range in the future, or a single day, which is its own average.
 */
export function averageDays(range: ChartRange, firstDay: string | null, today: CalendarDate): number | null {
  const from = range.kind === 'all'
    ? firstDay === null
      ? null
      : parseDate(firstDay)
    : range.from
  const to = range.to
    ? earlier(range.to, today)
    : today
  if (from === null || from.compare(to) >= 0)
    return null
  return countDays({ from, to })
}

function periodLabel(start: CalendarDate, level: Period): string {
  switch (level) {
    case 'year':
      return periodKey(start, level)
    case 'month':
      return format(start, shortMonthFormat)
    case 'day':
      return `${format(start, weekdayFormat)} ${start.day}`
  }
}

/** All periods from the first to the last day, also those only partly between them. */
function periodKeysBetween({ from, to }: DayRange, level: Period): string[] {
  const keys: string[] = []
  if (from.compare(to) > 0)
    return keys

  let start = periodStart(periodKey(from, level))
  while (start.compare(to) <= 0) {
    keys.push(periodKey(start, level))
    start = start.add({
      years: level === 'year'
        ? 1
        : 0,
      months: level === 'month'
        ? 1
        : 0,
      days: level === 'day'
        ? 1
        : 0,
    })
  }
  return keys
}

/**
 * The bars of the chart, ascending. `periods` are those the backend returned for this range and
 * level; the ones missing between them are added with zeros, but none after today.
 */
export function periodBars(range: ChartRange, level: Period, periods: PeriodStats[], today: CalendarDate): PeriodBar[] {
  const statsByKey = new Map(periods.map(stats => [stats.period, stats]))
  const firstKey = periods[0]?.period
  const from = range.kind === 'all'
    ? firstKey === undefined
      ? null
      : periodStart(firstKey)
    : range.from
  if (from === null)
    return []

  const emptyUntil = range.to
    ? earlier(range.to, today)
    : today
  // Together with the returned ones, so a scrobble dated in the future is not left out of the sum.
  const keys = new Set([
    ...periodKeysBetween({ from, to: emptyUntil }, level),
    ...statsByKey.keys(),
  ])

  // Where the filters set no limit, the period stays whole.
  const firstDay = range.kind === 'all'
    ? null
    : range.from
  const lastDay = range.kind !== 'all' && range.isOpenEnded
    ? null
    : range.to

  return [...keys].sort().map((key) => {
    const start = periodStart(key)
    const end = periodEnd(start, level)
    const days = {
      from: firstDay
        ? later(start, firstDay)
        : start,
      to: lastDay
        ? earlier(end, lastDay)
        : end,
    }
    const stats = statsByKey.get(key)
    return {
      period: key,
      count: stats?.count ?? 0,
      totalScrobbleDuration: stats?.totalScrobbleDuration ?? 0,
      label: periodLabel(start, level),
      name: daysLabel(days),
      days,
    }
  })
}
