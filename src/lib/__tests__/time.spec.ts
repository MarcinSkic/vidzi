import { describe, expect, it } from 'vitest'
import { formatClock, formatDuration, formatLocalDateTime, formatLocalDay, MISSING_VALUE } from '../time'

describe('formatDuration', () => {
  it.each([
    [0, '0s'],
    [45.9, '45s'],
    [60, '1m 00s'],
    [1385, '23m 05s'],
    [3599, '59m 59s'],
    [3600, '1h 00m'],
    [16859, '4h 40m'],
    [100 * 3600 + 5, '100h 00m'],
    [-3, '0s'],
    [null, MISSING_VALUE],
    [Number.NaN, MISSING_VALUE],
  ])('%s seconds', (seconds, expected) => {
    expect(formatDuration(seconds)).toBe(expected)
  })
})

describe('formatClock', () => {
  it('formats under an hour as m:ss', () => {
    expect(formatClock(0)).toBe('0:00')
    expect(formatClock(5)).toBe('0:05')
    expect(formatClock(72)).toBe('1:12')
    expect(formatClock(3599)).toBe('59:59')
  })

  it('formats from an hour as h:mm:ss, without wrapping into days', () => {
    expect(formatClock(3600)).toBe('1:00:00')
    expect(formatClock(3661)).toBe('1:01:01')
    expect(formatClock(100 * 3600 + 5)).toBe('100:00:05')
  })

  it('drops fractions and clamps negatives', () => {
    expect(formatClock(72.9)).toBe('1:12')
    expect(formatClock(-3)).toBe('0:00')
  })

  it('shows a dash for unknown values', () => {
    expect(formatClock(null)).toBe(MISSING_VALUE)
    expect(formatClock(Number.NaN)).toBe(MISSING_VALUE)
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
