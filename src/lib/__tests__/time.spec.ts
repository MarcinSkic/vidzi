import { describe, expect, it } from 'vitest'
import { formatDuration, formatLocalDateTime, formatLocalDay, MISSING_VALUE } from '../time'

describe('formatDuration', () => {
  it('formats under an hour as m:ss', () => {
    expect(formatDuration(0)).toBe('0:00')
    expect(formatDuration(5)).toBe('0:05')
    expect(formatDuration(72)).toBe('1:12')
    expect(formatDuration(3599)).toBe('59:59')
  })

  it('formats from an hour as h:mm:ss, without wrapping into days', () => {
    expect(formatDuration(3600)).toBe('1:00:00')
    expect(formatDuration(3661)).toBe('1:01:01')
    expect(formatDuration(100 * 3600 + 5)).toBe('100:00:05')
  })

  it('drops fractions and clamps negatives', () => {
    expect(formatDuration(72.9)).toBe('1:12')
    expect(formatDuration(-3)).toBe('0:00')
  })

  it('shows a dash for unknown values', () => {
    expect(formatDuration(null)).toBe(MISSING_VALUE)
    expect(formatDuration(Number.NaN)).toBe(MISSING_VALUE)
  })
})

describe('formatLocalDateTime', () => {
  it('shows a UTC time in local time', () => {
    // Built from local components, so the test holds in any time zone.
    const local = new Date(2026, 11, 1, 13, 5, 9, 192)
    expect(formatLocalDateTime(local.toISOString())).toBe('2026-12-01 13:05:09')
  })

  it('shows a dash for null and garbage', () => {
    expect(formatLocalDateTime(null)).toBe(MISSING_VALUE)
    expect(formatLocalDateTime('not a date')).toBe(MISSING_VALUE)
  })
})

describe('formatLocalDay', () => {
  it.each([
    [
      new Date(2026, 11, 30, 0, 0, 0, 0),
      'Wed, 30 December 2026',
    ],
    [
      new Date(2026, 11, 30, 23, 59, 59, 999),
      'Wed, 30 December 2026',
    ],
    [
      new Date(2026, 6, 1, 12),
      'Wed, 1 July 2026',
    ],
  ])('names the local day of %s', (local, expected) => {
    expect(formatLocalDay(local.toISOString())).toBe(expected)
  })

  it('names a missing date', () => {
    expect(formatLocalDay(null)).toBe('No date')
    expect(formatLocalDay('not a date')).toBe('No date')
  })
})
