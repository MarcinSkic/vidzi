import { describe, expect, it } from 'vitest'
import { EMPTY_FILTER_FORM, endOfLocalDayUtc, startOfLocalDayUtc, toFilters } from '../filters'

const day = { year: 2026, month: 3, day: 29 }

describe('local day → UTC', () => {
  it('starts at local midnight', () => {
    expect(startOfLocalDayUtc(day)).toBe(new Date(2026, 2, 29, 0, 0, 0, 0).toISOString())
  })

  it('ends at the last local millisecond of the day', () => {
    expect(endOfLocalDayUtc(day)).toBe(new Date(2026, 2, 29, 23, 59, 59, 999).toISOString())
  })

  it('produces UTC RFC 3339 with Z', () => {
    expect(startOfLocalDayUtc(day)).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/)
  })
})

describe('toFilters', () => {
  it('sends nulls for an empty form', () => {
    expect(toFilters(EMPTY_FILTER_FORM)).toEqual({
      fileNameRegex: null,
      fromDate: null,
      toDate: null,
      excludeImported: false,
    })
  })

  it('treats a whitespace-only regex as no filter but sends a real one unchanged', () => {
    expect(toFilters({ ...EMPTY_FILTER_FORM, fileNameRegex: '   ' }).fileNameRegex).toBeNull()
    expect(toFilters({ ...EMPTY_FILTER_FORM, fileNameRegex: ' ep 01' }).fileNameRegex).toBe(' ep 01')
  })

  it('converts both days and the checkbox', () => {
    const filters = toFilters({
      fileNameRegex: '',
      fromDay: day,
      toDay: day,
      excludeImported: true,
    })
    expect(filters.fromDate).toBe(startOfLocalDayUtc(day))
    expect(filters.toDate).toBe(endOfLocalDayUtc(day))
    expect(filters.excludeImported).toBe(true)
  })
})
