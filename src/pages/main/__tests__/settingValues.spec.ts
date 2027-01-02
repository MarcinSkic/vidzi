import { describe, expect, it } from 'vitest'
import { formatPercent, parseDbPath, parseLiveMinutes, parsePercent, parsePort } from '../settingValues'

describe('percent', () => {
  it.each([
    [0.7, '70'],
    [1, '100'],
    // Multiplied by 100, these have a long tail.
    [0.07, '7'],
    [0.29, '29'],
    [0.57, '57'],
    [0.555, '55.5'],
    [1e-7, '0.00001'],
    [1e-9, '1e-7'],
  ])('%s is shown as %s and comes back the same', (share, text) => {
    expect(formatPercent(share)).toBe(text)
    expect(parsePercent(text)).toBe(share)
  })

  it('survives the round trip for every tenth of a percent', () => {
    for (let tenths = 1; tenths <= 1000; tenths++) {
      const share = tenths / 1000
      expect(parsePercent(formatPercent(share))).toBe(share)
    }
  })

  it.each([
    [' 66,5 ', 0.665],
    ['0', undefined],
    ['100.1', undefined],
    ['-5', undefined],
    ['70%', undefined],
    ['', undefined],
  ])('"%s" -> %s', (text, expected) => {
    expect(parsePercent(text)).toBe(expected)
  })
})

it.each([
  ['10', 10],
  ['0.5', 0.5],
  ['1,5', 1.5],
  ['0', undefined],
  ['1e999', undefined],
  ['.', undefined],
  ['ten', undefined],
])('parseLiveMinutes: "%s"', (text, expected) => {
  expect(parseLiveMinutes(text)).toBe(expected)
})

it.each([
  ['1', 1],
  [' 9080 ', 9080],
  ['65535', 65535],
  ['65536', undefined],
  ['0', undefined],
  ['80.5', undefined],
  ['', undefined],
])('parsePort: "%s"', (text, expected) => {
  expect(parsePort(text)).toBe(expected)
})

it.each([
  ['', null],
  ['  ', null],
  [' D:\\a b.db ', 'D:\\a b.db'],
  ['"D:\\a b.db"', 'D:\\a b.db'],
  ['""', null],
  ['"D:\\a.db', '"D:\\a.db'],
])('parseDbPath: "%s"', (text, expected) => {
  expect(parseDbPath(text)).toBe(expected)
})
