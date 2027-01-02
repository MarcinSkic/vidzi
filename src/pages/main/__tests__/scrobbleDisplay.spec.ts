import type { ScrobbleModel } from '@/types/scrobbles'
import { describe, expect, it } from 'vitest'
import { markerLeft, missingText, placeText, progressText, scrobbleLines, segmentStyle, thumbnailIdOf, watchedPercent } from '../scrobbleDisplay'

const scrobble: ScrobbleModel = {
  id: '0a1b2c3d-0000-0000-0000-000000000001',
  fileName: 'OP2.mkv',
  title: 'Title of the file',
  inRepeat: false,
  videoDuration: 90,
  scrobbleDuration: null,
  playedAt: null,
  createdAt: '2026-12-01T12:16:00.000Z',
  source: 'file',
  location: 'F:\\Anime\\OP2.mkv',
  live: null,
  player: 'mpv',
}

describe('scrobbleLines', () => {
  it('shows what Discord shows, with the path in the tooltip', () => {
    const discord = { title: 'Steins;Gate', detail: 'Episode 2', coverUrl: null }
    expect(scrobbleLines(scrobble, discord)).toEqual({
      title: 'Steins;Gate',
      detail: 'Episode 2',
      tooltip: 'F:\\Anime\\OP2.mkv',
    })
    expect(scrobbleLines(scrobble, { ...discord, detail: null }).detail).toBeNull()
  })

  it('shows the title or the file name when Discord shows nothing', () => {
    expect(scrobbleLines(scrobble, null)).toEqual({
      title: 'Title of the file',
      detail: null,
      tooltip: 'F:\\Anime\\OP2.mkv',
    })
    expect(scrobbleLines({ ...scrobble, title: null }, null).title).toBe('OP2.mkv')
  })

  it('has the name in the tooltip when the path is not known', () => {
    expect(scrobbleLines({ ...scrobble, location: null }, null).tooltip).toBe('Title of the file')
  })
})

describe('thumbnailIdOf', () => {
  it('gives only scrobbles of files with a path', () => {
    expect(thumbnailIdOf(scrobble)).toBe(scrobble.id)
    expect(thumbnailIdOf({ ...scrobble, location: null })).toBeNull()
    expect(thumbnailIdOf({ ...scrobble, source: null })).toBeNull()
    expect(thumbnailIdOf({ ...scrobble, source: 'stream', location: 'https://example.com/a.mkv' })).toBeNull()
  })
})

describe('segmentStyle', () => {
  it.each([
    [0, 0.25, '0%', '25%'],
    [0.5, 0.75, '50%', '25%'],
    [0, 1, '0%', '100%'],
  ])('puts the part from %s to %s at %s, %s wide', (start, end, left, width) => {
    expect(segmentStyle({ start, end })).toEqual({
      left: `min(${left}, 100% - 2px)`,
      width,
      minWidth: '2px',
    })
  })
})

describe('markerLeft', () => {
  it('keeps half of the marker inside both ends', () => {
    expect(markerLeft(0.25, 3)).toBe('clamp(3px, 25%, 100% - 3px)')
  })
})

describe('watchedPercent', () => {
  it('adds the parts up', () => {
    expect(watchedPercent([])).toBe(0)
    expect(watchedPercent([
      { start: 0, end: 0.25 },
      { start: 0.5, end: 0.625 },
    ])).toBe(38)
  })
})

describe('placeText', () => {
  it('is the time of a place in the file', () => {
    expect(placeText(0.7, 90)).toBe('1:03')
    expect(placeText(62.6 / 90, 90)).toBe('1:02')
    expect(placeText(0.5, 7200)).toBe('1:00:00')
    expect(placeText(0.5, null)).toBe('—')
  })
})

describe('missingText', () => {
  it.each([
    // the threshold is ahead
    [0.7, 720, null],
    // counted
    [null, 0, null],
    [null, 720, '12:00 more needed, go back to an unwatched part'],
    [null, 0.2, '0:01 more needed, go back to an unwatched part'],
  ])('scrobble at %s, %s s missing -> %s', (scrobbleAt, missingSeconds, expected) => {
    expect(missingText({
      ranges: [],
      position: 0.9,
      scrobbleAt,
      missingSeconds,
    })).toBe(expected)
  })
})

describe('progressText', () => {
  it('has a dash for an unknown length', () => {
    expect(progressText(45, 90)).toBe('0:45 / 1:30')
    expect(progressText(45, null)).toBe('0:45 / —')
  })
})
