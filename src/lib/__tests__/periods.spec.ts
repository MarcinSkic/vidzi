import type { ChartRange, DayRange } from '../periods'
import type { Period } from '@/types/query'
import type { PeriodStats } from '@/types/scrobbles'
import { parseDate } from '@internationalized/date'
import { describe, expect, it } from 'vitest'
import { EMPTY_FILTER_FORM, toFilters } from '../filters'
import { averageDays, chartRange, higherRange, periodBars, periodLevel, rangeLabel, shiftLabel, shiftRange } from '../periods'

const today = parseDate('2026-12-30')

/** The range of filters set in the form, so the way to UTC and back is tested too. */
function range(from: string | null, to: string | null): ChartRange {
  return chartRange(toFilters({
    ...EMPTY_FILTER_FORM,
    fromDay: from === null
      ? undefined
      : parseDate(from),
    toDay: to === null
      ? undefined
      : parseDate(to),
  }), today)
}

function text(days: DayRange | null | undefined): string | null {
  return days
    ? `${days.from.toString()}..${days.to.toString()}`
    : null
}

function stats(period: string, count = 1): PeriodStats {
  return { period, count, totalScrobbleDuration: count * 60 }
}

function bars(shown: ChartRange, periods: PeriodStats[]) {
  return periodBars(shown, periodLevel(shown), periods, today)
}

describe('range, level and label', () => {
  it.each<[string | null, string | null, ChartRange['kind'], Period, string]>([
    [null, null, 'all', 'year', 'All years'],
    [
      null,
      '2026-12-03',
      'all',
      'year',
      'Until 2026-12-03',
    ],
    [
      '2026-01-01',
      '2026-12-31',
      'year',
      'month',
      '2026',
    ],
    [
      '2024-01-01',
      '2024-12-31',
      'year',
      'month',
      '2024',
    ],
    [
      '2026-12-01',
      '2026-12-31',
      'month',
      'day',
      'December 2026',
    ],
    [
      '2024-02-01',
      '2024-02-29',
      'month',
      'day',
      'February 2024',
    ],
    [
      '2024-02-01',
      '2024-02-28',
      'days',
      'day',
      '2024-02-01 – 2024-02-28',
    ],
    [
      '2026-12-03',
      '2026-12-16',
      'days',
      'day',
      '2026-12-03 – 2026-12-16',
    ],
    [
      '2026-12-30',
      '2026-12-30',
      'days',
      'day',
      '2026-12-30',
    ],
    [
      '2026-01-01',
      '2026-01-31',
      'month',
      'day',
      'January 2026',
    ],
    [
      '2026-01-02',
      '2026-02-01',
      'days',
      'day',
      '2026-01-02 – 2026-02-01',
    ],
    [
      '2026-01-02',
      '2026-02-02',
      'days',
      'month',
      '2026-01-02 – 2026-02-02',
    ],
    [
      '2025-01-01',
      '2026-01-01',
      'days',
      'month',
      '2025-01-01 – 2026-01-01',
    ],
    [
      '2025-01-01',
      '2026-01-02',
      'days',
      'year',
      '2025-01-01 – 2026-01-02',
    ],
    [
      '2025-01-01',
      '2026-12-31',
      'days',
      'year',
      '2025-01-01 – 2026-12-31',
    ],
    // no last day: until today
    [
      '2026-12-03',
      null,
      'days',
      'day',
      '2026-12-03 – 2026-12-30',
    ],
    [
      '2027-01-05',
      null,
      'days',
      'day',
      '2027-01-05',
    ],
  ])('%s – %s', (from, to, kind, level, label) => {
    const shown = range(from, to)
    expect(shown.kind).toBe(kind)
    expect(periodLevel(shown)).toBe(level)
    expect(rangeLabel(shown)).toBe(label)
  })

  it('ignores a time that is not a date', () => {
    expect(chartRange({ fromDate: 'yesterday' }, today).kind).toBe('all')
  })
})

describe('shiftRange', () => {
  it.each([
    [
      '2024-01-01',
      '2024-12-31',
      '2023-01-01..2023-12-31',
      '2025-01-01..2025-12-31',
    ],
    [
      '2024-02-01',
      '2024-02-29',
      '2024-01-01..2024-01-31',
      '2024-03-01..2024-03-31',
    ],
    [
      '2026-01-01',
      '2026-01-31',
      '2025-12-01..2025-12-31',
      '2026-02-01..2026-02-28',
    ],
    [
      '2026-12-03',
      '2026-12-16',
      '2026-11-19..2026-12-02',
      '2026-12-17..2026-12-30',
    ],
    // the clocks change in most of Europe
    [
      '2026-03-28',
      '2026-03-30',
      '2026-03-25..2026-03-27',
      '2026-03-31..2026-04-02',
    ],
    // a new range may start today, but not later
    [
      '2026-12-29',
      '2026-12-29',
      '2026-12-28..2026-12-28',
      '2026-12-30..2026-12-30',
    ],
    [
      '2026-12-30',
      '2026-12-30',
      '2026-12-29..2026-12-29',
      null,
    ],
    [
      '2026-01-01',
      '2026-12-31',
      '2025-01-01..2025-12-31',
      null,
    ],
    [
      '2026-12-01',
      '2026-12-31',
      '2026-11-01..2026-11-30',
      null,
    ],
    [
      '2026-12-21',
      null,
      '2026-12-11..2026-12-20',
      null,
    ],
    [null, null, null, null],
    [null, '2025-05-05', null, null],
  ])('%s – %s', (from, to, before, after) => {
    const shown = range(from, to)
    expect(text(shiftRange(shown, -1, today))).toBe(before)
    expect(text(shiftRange(shown, 1, today))).toBe(after)
  })
})

describe('shiftLabel', () => {
  it.each([
    [
      '2026-01-01',
      '2026-12-31',
      'Back by a year',
      'Forward by a year',
    ],
    [
      '2026-12-01',
      '2026-12-31',
      'Back by a month',
      'Forward by a month',
    ],
    [
      '2026-12-03',
      '2026-12-16',
      'Back by 14 days',
      'Forward by 14 days',
    ],
    [
      '2026-12-30',
      '2026-12-30',
      'Back by a day',
      'Forward by a day',
    ],
    [
      null,
      null,
      'Previous period',
      'Next period',
    ],
  ])('%s – %s', (from, to, back, forward) => {
    expect(shiftLabel(range(from, to), -1)).toBe(back)
    expect(shiftLabel(range(from, to), 1)).toBe(forward)
  })
})

describe('higherRange', () => {
  it.each([
    [
      '2026-12-30',
      '2026-12-30',
      'December 2026',
      '2026-12-01..2026-12-31',
    ],
    [
      '2026-01-25',
      '2026-02-05',
      'January 2026',
      '2026-01-01..2026-01-31',
    ],
    [
      '2026-12-01',
      '2026-12-31',
      '2026',
      '2026-01-01..2026-12-31',
    ],
    [
      '2026-01-01',
      '2026-12-31',
      'All years',
      null,
    ],
    [
      '2026-01-05',
      '2026-03-05',
      'All years',
      null,
    ],
    [null, '2026-03-05', 'All years', null],
  ])('%s – %s', (from, to, label, days) => {
    const higher = higherRange(range(from, to))
    expect(higher?.label).toBe(label)
    expect(text(higher?.days)).toBe(days)
  })

  it('has nothing above everything', () => {
    expect(higherRange(range(null, null))).toBeNull()
  })
})

describe('periodBars', () => {
  it('fills everything from the first returned year to the current one', () => {
    const result = bars(range(null, null), [
      stats('2023', 5),
      stats('2025', 2),
    ])
    expect(result.map(bar => [bar.period, bar.count, bar.totalScrobbleDuration])).toEqual([
      ['2023', 5, 300],
      ['2024', 0, 0],
      ['2025', 2, 120],
      ['2026', 0, 0],
    ])
    expect(text(result[3]?.days)).toBe('2026-01-01..2026-12-31')
  })

  it('fills a past year and stops a current one at today', () => {
    expect(bars(range('2024-01-01', '2024-12-31'), [])).toHaveLength(12)

    const early = parseDate('2026-03-01')
    const result = periodBars(range('2026-01-01', '2026-12-31'), 'month', [
      stats('2026-02'),
    ], early)
    expect(result.map(bar => bar.label)).toEqual(['Jan 2026', 'Feb 2026', 'Mar 2026'])
    expect(result[1]).toMatchObject({ name: 'February 2026', count: 1 })
    expect(text(result[2]?.days)).toBe('2026-03-01..2026-03-31')
  })

  it('shows the days of a month', () => {
    const result = bars(range('2026-12-01', '2026-12-31'), [
      stats('2026-12-30'),
    ])
    expect(result).toHaveLength(30)
    expect(result.at(-1)).toMatchObject({ label: 'Wed 30', name: '2026-12-30', count: 1 })
    expect(bars(range('2024-02-01', '2024-02-29'), []).at(-1)?.label).toBe('Thu 29')
  })

  it('cuts the days of the first and the last bar to the range', () => {
    const result = bars(range('2026-10-20', '2026-12-05'), [])
    expect(result.map(bar => text(bar.days))).toEqual([
      '2026-10-20..2026-10-31',
      '2026-11-01..2026-11-30',
      '2026-12-01..2026-12-05',
    ])
    expect(result.map(bar => bar.name)).toEqual(['2026-10-20 – 2026-10-31', 'November 2026', '2026-12-01 – 2026-12-05'])
    expect(text(bars(range(null, '2025-05-05'), [
      stats('2025'),
    ])[0]?.days)).toBe('2025-01-01..2025-05-05')
  })

  it('does not cut where the filters have no last day', () => {
    expect(text(bars(range('2026-10-20', null), []).at(-1)?.days)).toBe('2026-12-01..2026-12-31')
  })

  it.each([
    [null, null],
    ['2027-01-01', '2027-12-31'],
    ['2026-12-31', '2027-03-31'],
    ['2027-01-05', null],
    // the wrong order
    ['2026-12-16', '2026-12-03'],
  ])('is empty without scrobbles: %s – %s', (from, to) => {
    expect(bars(range(from, to), [])).toEqual([])
  })

  it('keeps scrobbles dated in the future', () => {
    const result = bars(range(null, null), [
      stats('2026'),
      stats('2028'),
    ])
    expect(result.map(bar => bar.period)).toEqual(['2026', '2028'])
  })
})

describe('averageDays', () => {
  it.each([
    // a past range as a whole, also before the first scrobble
    [
      '2024-02-01',
      '2024-02-29',
      '2024-02-20',
      29,
    ],
    // the current ones only until today
    [
      '2026-12-01',
      '2026-12-31',
      '2026-12-05',
      30,
    ],
    ['2026-12-21', null, '2026-12-25', 10],
    // no first day: from the first scrobble
    [null, null, '2026-12-21', 10],
    [null, '2025-05-05', '2025-05-01', 5],
    [null, null, null, null],
    // a single day, and the future
    [
      '2026-12-29',
      '2026-12-29',
      '2026-12-29',
      null,
    ],
    [null, null, '2026-12-30', null],
    [
      '2026-12-30',
      '2026-12-31',
      '2026-12-30',
      null,
    ],
    [
      '2027-01-01',
      '2027-12-31',
      '2027-01-05',
      null,
    ],
  ])('%s – %s, first scrobble %s', (from, to, firstDay, expected) => {
    expect(averageDays(range(from, to), firstDay, today)).toBe(expected)
  })
})
