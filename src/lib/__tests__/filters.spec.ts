import { describe, expect, it } from 'vitest'
import { EMPTY_FILTER_FORM, endOfLocalDayUtc, escapeForRegex, startOfLocalDayUtc, toFilters } from '../filters'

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

describe('escapeForRegex', () => {
  it('escapes the same characters as Rust, and no others', () => {
    expect(escapeForRegex(String.raw`\.+*?()|[]{}^$#&-~`))
      .toBe(String.raw`\\\.\+\*\?\(\)\|\[\]\{\}\^\$\#\&\-\~`)
    // Rust rejects e.g. `\ż` and gives `\d` another meaning.
    expect(escapeForRegex(' Zażółć_01, 進撃!\'@%=;/:"<> ')).toBe(' Zażółć_01, 進撃!\'@%=;/:"<> ')
  })

  it.each([
    '[Group] Show - 01 (1080p) [A1B2].mkv',
    ' spaces at the ends ',
    'R&B #1 ~live~ {x} a+b=c^2 $5?.mp3',
    'C:\\d\\w',
    'Zażółć 進撃の巨人 🎵.flac',
    '',
  ])('matches only the name itself: "%s"', (name) => {
    const pattern = new RegExp(`^${escapeForRegex(name)}$`)
    expect(pattern.test(name)).toBe(true)
    expect(pattern.test(`x${name}`)).toBe(false)
    expect(pattern.test(`${name}x`)).toBe(false)
  })

  it('does not let a dot match another character', () => {
    expect(new RegExp(`^${escapeForRegex('a.mkv')}$`).test('a_mkv')).toBe(false)
  })
})

describe('toFilters', () => {
  it('sends nulls for an empty form', () => {
    expect(toFilters(EMPTY_FILTER_FORM)).toEqual({
      fileRegex: null,
      fromDate: null,
      toDate: null,
      excludeImported: false,
    })
  })

  it('treats a whitespace-only regex as no filter but sends a real one unchanged', () => {
    expect(toFilters({ ...EMPTY_FILTER_FORM, fileRegex: '   ' }).fileRegex).toBeNull()
    expect(toFilters({ ...EMPTY_FILTER_FORM, fileRegex: ' ep 01' }).fileRegex).toBe(' ep 01')
  })

  it('converts both days and the checkbox', () => {
    const filters = toFilters({
      fileRegex: '',
      fromDay: day,
      toDay: day,
      excludeImported: true,
    })
    expect(filters.fromDate).toBe(startOfLocalDayUtc(day))
    expect(filters.toDate).toBe(endOfLocalDayUtc(day))
    expect(filters.excludeImported).toBe(true)
  })
})
