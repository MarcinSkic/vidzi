import { describe, expect, it } from 'vitest'
import { isMessageShown, isNothingScrobbledShown } from '../statusMessages'

describe('isMessageShown', () => {
  it.each([
    ['Scrobble progress: 72s/63s', true, false],
    // a live stream has no bar
    ['Scrobble progress: 72s/600s', false, true],
    ['VLC is paused', true, true],
    ['Measuring the file length', false, true],
    ['New Scrobble: opened mpv', true, true],
    ['Can\'t connect to VLC: incorrect password', true, true],
  ])('%s, bar: %s -> %s', (message, hasProgressBar, expected) => {
    expect(isMessageShown(message, hasProgressBar)).toBe(expected)
  })
})

describe('isNothingScrobbledShown', () => {
  it.each([
    ['Nothing is playing', false],
    ['No player is tracked', false],
    ['Can\'t connect to VLC: incorrect password', true],
    ['mpv is loading a file', true],
  ])('%s -> %s', (message, expected) => {
    expect(isNothingScrobbledShown(message)).toBe(expected)
  })
})
