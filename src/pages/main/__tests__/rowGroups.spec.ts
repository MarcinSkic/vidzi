import { describe, expect, it } from 'vitest'
import { groupHeadings } from '../rowGroups'

describe('groupHeadings', () => {
  it.each([
    [[], []],
    [
      ['a'],
      ['a'],
    ],
    [
      ['a', 'a', 'b', 'b', 'a'],
      ['a', null, 'b', null, 'a'],
    ],
  ])('%j', (rows, expected) => {
    expect(groupHeadings(rows, row => row)).toEqual(expected)
  })
})
