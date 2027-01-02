import type { ScrobbleModel } from '@/types/scrobbles'
import { describe, expect, it } from 'vitest'
import { progressPercent, progressText, scrobbleLines, thumbnailIdOf } from '../scrobbleDisplay'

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

describe('progressPercent', () => {
  it.each([
    [45, 90, 50],
    [100, 90, 100],
    [45, null, null],
    [null, 90, null],
    [45, 0, null],
  ])('%s of %s seconds is %s', (watched, total, expected) => {
    expect(progressPercent(watched, total)).toBe(expected)
  })
})

describe('progressText', () => {
  it('has a dash for an unknown length', () => {
    expect(progressText(45, 90)).toBe('0:45 / 1:30')
    expect(progressText(45, null)).toBe('0:45 / —')
  })
})
