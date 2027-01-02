import type { DiscordConfig } from '@/types/discord'
import type { ScrobbleModel } from '@/types/scrobbles'
import { describe, expect, it } from 'vitest'
import { addableFolders, anilistObstacle, findDiscordFile } from '../scrobbleAnilist'

const config: DiscordConfig = {
  // Entries can also be prepared while Discord is off.
  enabled: false,
  pauseMinutes: 2,
  folders: [
    {
      path: 'F:\\Anime',
      anilist: null,
      nameRegex: '',
      line1: '{{ anilist or file }}',
      line2: '',
      thumbnailSource: null,
    },
  ],
  files: [
    {
      path: 'F:\\Anime\\OP.mkv',
      anilist: { id: 1, title: 'Opening', coverUrl: null },
    },
    // Its folder has been removed from the list.
    {
      path: 'G:\\Old\\ED.mkv',
      anilist: { id: 2, title: 'Ending', coverUrl: null },
    },
  ],
  defaultNameRegex: '',
}

function scrobble(location: string | null, source: ScrobbleModel['source'] = 'file'): ScrobbleModel {
  return {
    id: '0a1b2c3d-0000-0000-0000-000000000001',
    fileName: 'a.mkv',
    title: null,
    inRepeat: false,
    videoDuration: 90,
    scrobbleDuration: null,
    playedAt: null,
    createdAt: '2026-12-01T12:16:00.000Z',
    source,
    location,
    live: null,
    player: null,
  }
}

describe('anilistObstacle', () => {
  it.each(['F:\\Anime\\a.mkv', 'f:/anime/Show/a.mkv'])('allows a file in a folder from the list: %s', (path) => {
    expect(anilistObstacle(scrobble(path), config)).toBeNull()
  })

  it.each([
    [
      'The path of this file was not saved',
      scrobble(null, null),
    ],
    [
      'The path of this file was not saved',
      scrobble(null),
    ],
    [
      'Not a file',
      scrobble('https://example.com/a.mkv', 'stream'),
    ],
    [
      'Not a file',
      scrobble(null, 'disc'),
    ],
    [
      'Not a file',
      scrobble('ftp://example.com/a.mkv', null),
    ],
    [
      'This path cannot be used',
      scrobble('F:\\Anime\\..\\a.mkv'),
    ],
    [
      'This path cannot be used',
      scrobble('F:\\Anime\\Show'),
    ],
    [
      'Its folder is not on the Discord list',
      scrobble('F:\\Anime2\\a.mkv'),
    ],
    [
      'Its folder is not on the Discord list',
      scrobble('G:\\Old\\ED.mkv'),
    ],
  ])('%s: %o', (reason, row) => {
    expect(anilistObstacle(row, config)).toBe(reason)
  })

  it('waits for the settings', () => {
    expect(anilistObstacle(scrobble('F:\\Anime\\a.mkv'), null)).toBe('Discord settings are not loaded')
  })
})

describe('findDiscordFile', () => {
  it('finds the entry in any letter case, also when the folder is no longer on the list', () => {
    expect(findDiscordFile('f:/anime/op.MKV', config)?.anilist.id).toBe(1)
    expect(findDiscordFile('G:\\Old\\ED.mkv', config)?.anilist.id).toBe(2)
  })

  it('finds nothing for another file or without the settings', () => {
    expect(findDiscordFile('F:\\Anime\\Show\\OP.mkv', config)).toBeNull()
    expect(findDiscordFile('F:\\Anime\\OP.mkv', null)).toBeNull()
  })
})

describe('addableFolders', () => {
  it('offers the folders of a file outside the list', () => {
    expect(addableFolders(scrobble('X:\\New\\S1\\a.mkv'), config)).toEqual(['X:\\New\\S1', 'X:\\New'])
  })

  it('offers nothing without the settings, a file or a path', () => {
    expect(addableFolders(scrobble('X:\\New\\a.mkv'), null)).toEqual([])
    expect(addableFolders(scrobble('X:\\New\\a.mkv', 'stream'), config)).toEqual([])
    expect(addableFolders(scrobble(null), config)).toEqual([])
  })

  it('offers nothing for a file already in a folder from the list', () => {
    const [listed] = config.folders
    expect(addableFolders(scrobble(`${listed?.path}\\Sub\\a.mkv`), config)).toEqual([])
  })
})
