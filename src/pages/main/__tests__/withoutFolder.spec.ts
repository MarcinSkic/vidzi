import { describe, expect, it } from 'vitest'
import { withoutFolderText } from '../withoutFolder'

describe('withoutFolderText', () => {
  it.each([
    [0, null],
    [1, '1 scrobble without a folder'],
    [1939, '1,939 scrobbles without a folder'],
  ])('%i', (count, expected) => {
    expect(withoutFolderText(count)).toBe(expected)
  })
})
