import { expect, it } from 'vitest'
import { parsePauseMinutes } from '../pauseMinutes'

it.each([
  ['0', 0],
  [' 15 ', 15],
  ['1440', 1440],
  ['1441', null],
  ['', null],
  ['-1', null],
  ['1.5', null],
  ['two', null],
])('parsePauseMinutes: "%s"', (text, expected) => {
  expect(parsePauseMinutes(text)).toBe(expected)
})
