import { describe, expect, it } from 'vitest'
import { foldersSortColumnSchema, historySortColumnSchema } from '../query'
import { filesPageSchema, foldersPageSchema, scrobblesByPeriodSchema, scrobblesPageSchema, totalTimeSchema } from '../scrobbles'
import { statusSchema } from '../status'

const scrobble = {
  id: '3f2b8c1e-5d4a-4b6f-9c7e-1a2b3c4d5e6f',
  fileName: 'Episode 01.mkv',
  title: 'Episode 01',
  inRepeat: false,
  videoDuration: 1440,
  scrobbleDuration: 1200,
  playedAt: '2026-12-01T12:15:01.192Z',
  createdAt: '2026-12-01T12:15:01.192Z',
  source: 'file',
  location: 'F:\\Series\\Episode 01.mkv',
  live: false,
  player: 'vlc',
}

const otherScrobble = {
  player: 'mpv',
  name: 'Episode 02',
  isPlaying: true,
  scrobbleDuration: 12.5,
  totalDuration: 1440.2,
  saved: false,
}

describe('statusSchema', () => {
  it('accepts a status while scrobbling', () => {
    const status = {
      message: 'Scrobbling',
      currentScrobble: scrobble,
      discord: { title: 'Title', detail: 'Episode 2', coverUrl: 'https://s4.anilist.co/1.jpg' },
      scrobbleDuration: 72.5,
      totalDuration: 1440,
      progress: {
        ranges: [
          { start: 0, end: 0.05 },
          { start: 0.5, end: 0.6 },
        ],
        position: 0.6,
        scrobbleAt: null,
        missingSeconds: 790.5,
      },
      currentScrobbleSaved: true,
      otherScrobbles: [otherScrobble],
      warnings: ['Unknown key in settings.json: foo'],
    }
    expect(statusSchema.parse(status)).toEqual(status)
  })

  it('accepts the nulls of an idle status and a scrobble of unknown length', () => {
    const idle = {
      message: 'VLC is not running',
      currentScrobble: null,
      discord: null,
      scrobbleDuration: null,
      totalDuration: null,
      progress: null,
      currentScrobbleSaved: false,
      otherScrobbles: [],
      warnings: [],
    }
    expect(statusSchema.safeParse(idle).success).toBe(true)

    const unknownLength = {
      ...idle,
      currentScrobble: {
        ...scrobble,
        title: null,
        videoDuration: null,
        scrobbleDuration: null,
        playedAt: null,
      },
    }
    expect(statusSchema.safeParse(unknownLength).success).toBe(true)
  })

  it('rejects a missing field and a wrong type', () => {
    expect(statusSchema.safeParse({ message: 'x' }).success).toBe(false)
    expect(statusSchema.safeParse({
      message: 'x',
      currentScrobble: null,
      discord: null,
      scrobbleDuration: '12',
      totalDuration: null,
      progress: null,
      currentScrobbleSaved: false,
      otherScrobbles: [],
      warnings: [],
    }).success).toBe(false)
  })

  it.each([
    [
      { totalDuration: null },
      true,
    ],
    [
      { player: null },
      false,
    ],
    [
      { player: 'winamp' },
      false,
    ],
    [
      { scrobbleDuration: null },
      false,
    ],
    [
      { saved: undefined },
      false,
    ],
  ])('checks the other scrobbles: %o', (change, isValid) => {
    const status = {
      message: 'VLC is paused',
      currentScrobble: scrobble,
      discord: null,
      scrobbleDuration: 72.5,
      totalDuration: 1440,
      progress: null,
      currentScrobbleSaved: false,
      otherScrobbles: [
        {
          ...otherScrobble,
          ...change,
        },
      ],
      warnings: [],
    }
    expect(statusSchema.safeParse(status).success).toBe(isValid)
  })
})

describe('scrobblesPageSchema', () => {
  it('accepts a page', () => {
    expect(scrobblesPageSchema.parse({
      items: [scrobble],
      total: 4321,
      days: [],
    }).total).toBe(4321)
    expect(scrobblesPageSchema.safeParse({ items: [], total: 0, days: [] }).success).toBe(true)
    expect(scrobblesPageSchema.safeParse({ items: [], total: 0 }).success).toBe(false)
  })

  it('accepts a scrobble of unknown origin', () => {
    const unknown = {
      ...scrobble,
      source: null,
      location: null,
      live: null,
      player: null,
    }
    expect(scrobblesPageSchema.safeParse({
      items: [unknown],
      total: 1,
      days: [],
    }).success).toBe(true)
  })

  it.each([
    { source: 'usb' },
    { player: 'winamp' },
    { live: 1 },
    { location: undefined },
  ])('rejects a wrong origin: %o', (wrong) => {
    expect(scrobblesPageSchema.safeParse({
      items: [
        {
          ...scrobble,
          ...wrong,
        },
      ],
      total: 1,
      days: [],
    }).success).toBe(false)
  })

  it('rejects dates that are not UTC RFC 3339 with Z', () => {
    const local = { ...scrobble, playedAt: '2026-12-01 13:15:01' }
    expect(scrobblesPageSchema.safeParse({
      items: [local],
      total: 1,
      days: [],
    }).success).toBe(false)
  })

  it('accepts legacy values: an uppercase GUID and a negative duration', () => {
    const legacy = { ...scrobble, id: '3F2B8C1E-5D4A-0B6F-1C7E-1A2B3C4D5E6F', videoDuration: -1 }
    expect(scrobblesPageSchema.safeParse({
      items: [legacy],
      total: 1,
      days: [],
    }).success).toBe(true)
  })

  it('rejects an id that is not a UUID and fractional whole-second durations', () => {
    expect(scrobblesPageSchema.safeParse({
      items: [
        { ...scrobble, id: '42' },
      ],
      total: 1,
      days: [],
    }).success).toBe(false)
    expect(scrobblesPageSchema.safeParse({
      items: [
        { ...scrobble, videoDuration: 1.5 },
      ],
      total: 1,
      days: [],
    }).success).toBe(false)
  })
})

describe('filesPageSchema', () => {
  it('accepts fractional averages and a null duration', () => {
    const row = {
      fileName: 'a.mkv',
      duration: null,
      totalScrobbleDuration: 1234.5,
      repeatCount: 0,
      count: 3,
      thumbnailScrobbleId: null,
    }
    expect(filesPageSchema.safeParse({
      items: [
        row,
        { ...row, duration: 1439.67, thumbnailScrobbleId: scrobble.id },
      ],
      total: 2,
    }).success).toBe(true)
  })

  it('rejects a fractional count', () => {
    const row = {
      fileName: 'a.mkv',
      duration: 10,
      totalScrobbleDuration: 10,
      repeatCount: 0,
      count: 1.5,
      thumbnailScrobbleId: null,
    }
    expect(filesPageSchema.safeParse({
      items: [row],
      total: 1,
      days: [],
    }).success).toBe(false)
  })
})

describe('foldersPageSchema', () => {
  const page = {
    items: [
      {
        folder: 'F:\\Anime',
        fileCount: 2,
        count: 3,
        totalScrobbleDuration: 1234.5,
        thumbnailScrobbleId: scrobble.id,
      },
    ],
    total: 1,
    withoutFolder: 4,
  }

  it('accepts a page, also without folders', () => {
    expect(foldersPageSchema.parse(page)).toEqual(page)
    expect(foldersPageSchema.safeParse({ items: [], total: 0, withoutFolder: 0 }).success).toBe(true)
  })

  it('rejects a page without the number of scrobbles in no folder', () => {
    expect(foldersPageSchema.safeParse({ ...page, withoutFolder: undefined }).success).toBe(false)
  })
})

describe('totalTimeSchema', () => {
  it('accepts sums and rejects nulls', () => {
    expect(totalTimeSchema.safeParse({ totalVideoDuration: 0, totalScrobbleDuration: 10.25 }).success).toBe(true)
    expect(totalTimeSchema.safeParse({ totalVideoDuration: null, totalScrobbleDuration: 0 }).success).toBe(false)
  })
})

describe('scrobblesByPeriodSchema', () => {
  it.each([
    ['2026', true],
    ['2026-12', true],
    ['2026-12-30', true],
    ['', false],
    ['2026-1', false],
  ])('period "%s"', (period, isValid) => {
    expect(scrobblesByPeriodSchema.safeParse({
      periods: [
        { period, count: 2, totalScrobbleDuration: 10.5 },
      ],
      undated: 0,
      firstDay: '2026-12-30',
    }).success).toBe(isValid)
  })

  it.each([
    [null, true],
    ['2026', false],
    [undefined, false],
  ])('first day %s', (firstDay, isValid) => {
    expect(scrobblesByPeriodSchema.safeParse({ periods: [], undated: 0, firstDay }).success).toBe(isValid)
  })
})

describe('sort column schemas', () => {
  it('list exactly the backend history columns', () => {
    expect(historySortColumnSchema.options).toEqual([
      'playedAt',
      'fileName',
      'title',
      'videoDuration',
      'scrobbleDuration',
    ])
  })

  it('list exactly the backend folder columns', () => {
    expect(foldersSortColumnSchema.options).toEqual([
      'folder',
      'fileCount',
      'count',
      'totalScrobbleDuration',
    ])
  })
})
