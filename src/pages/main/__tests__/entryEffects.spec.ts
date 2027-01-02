import type { DiscordConfig } from '@/types/discord'
import type { ScrobbleChanges } from '@/types/query'
import type { OwnEntry } from '@/types/scrobbles'
import { describe, expect, it } from 'vitest'
import { entryEffects, entryEffectsLabel, freedEntries } from '../entryEffects'

const anilist = { id: 1, title: 'Opening', coverUrl: null }
const config: DiscordConfig = {
  enabled: true,
  pauseMinutes: 2,
  folders: [
    {
      path: 'F:\\Anime',
      anilist: null,
      nameRegex: '',
      line1: '{{ file }}',
      line2: '',
      thumbnailSource: null,
    },
  ],
  files: [
    { path: 'F:\\Anime\\A\\a.mkv', anilist },
    { path: 'F:\\Anime\\B\\a.mkv', anilist },
    { path: 'F:\\Anime\\taken.mkv', anilist },
  ],
  defaultNameRegex: '',
}
const inA: OwnEntry = {
  path: 'F:\\Anime\\A\\a.mkv',
  count: 2,
  total: 2,
  renamable: 2,
}
const inB: OwnEntry = {
  path: 'F:\\Anime\\B\\a.mkv',
  count: 1,
  total: 3,
  renamable: 1,
}

function changes(changed: Partial<ScrobbleChanges>): ScrobbleChanges {
  return {
    fileName: null,
    title: null,
    location: null,
    renameInPath: false,
    updateAnilist: true,
    ...changed,
  }
}
const nothing = {
  moved: 0,
  copied: 0,
  removed: 0,
  isOutsideFolders: false,
}

describe('entryEffects', () => {
  it('moves an entry nobody else needs and copies the others', () => {
    const rename = changes({ fileName: 'b.mkv', renameInPath: true })
    expect(entryEffects([inA, inB], rename, config)).toEqual({ ...nothing, moved: 1, copied: 1 })
  })

  it('copies an entry when some of the paths do not end with the old name', () => {
    const entry = { ...inA, renamable: 1 }
    const rename = changes({ fileName: 'b.mkv', renameInPath: true })
    expect(entryEffects([entry], rename, config)).toEqual({ ...nothing, copied: 1 })
    expect(entryEffects([entry], changes({ location: 'F:\\Anime\\b.mkv' }), config)).toEqual({ ...nothing, moved: 1 })
  })

  it('does nothing while the paths stay', () => {
    for (const changed of [
      { fileName: 'b.mkv' },
      { title: 'X' },
      { location: 'f:/anime/a/A.mkv' },
    ])
      expect(entryEffects([inA], changes(changed), config)).toEqual(nothing)
  })

  it('removes an entry when the new path has its own or cannot have any', () => {
    for (const location of ['F:\\Anime\\Taken.mkv', '', 'https://example.com/a.mkv'])
      expect(entryEffects([inA, inB], changes({ location }), config), location).toEqual({ ...nothing, removed: 1 })
  })

  it('compares other spellings of a path and an address of a file', () => {
    const spelled = { ...inA, path: 'f:/ANIME/a/A.mkv' }
    for (const location of ['F:\\Anime\\A\\a.mkv', 'file:///F:/Anime/A/a.mkv', 'FILE:///f:/anime/%41/a.mkv'])
      expect(entryEffects([spelled], changes({ location }), config), location).toEqual(nothing)
    expect(entryEffects([spelled], changes({ location: 'file:///f:/anime/TAKEN.mkv' }), config)).toEqual({ ...nothing, removed: 1 })
    expect(entryEffects([spelled], changes({ location: 'file:///F:/Anime/new.mkv' }), config)).toEqual({ ...nothing, moved: 1 })
  })

  it('gives one new path only one entry and warns outside the folders', () => {
    expect(entryEffects([
      inA,
      { ...inB, total: 1 },
    ], changes({ location: 'G:\\a.mkv' }), config))
      .toEqual({
        moved: 1,
        copied: 0,
        removed: 1,
        isOutsideFolders: true,
      })
  })
})

describe('entryEffectsLabel', () => {
  it('is there only when something changes', () => {
    expect(entryEffectsLabel(nothing)).toBeNull()
    expect(entryEffectsLabel({ ...nothing, moved: 1 })).toMatch(/^Move/)
    expect(entryEffectsLabel({ ...nothing, copied: 1 })).toMatch(/^Copy/)
    expect(entryEffectsLabel({ ...nothing, moved: 2, removed: 1 })).toBe('Update the AniList entries of files: 2 moved, 1 removed')
  })
})

describe('freedEntries', () => {
  it('counts the files without scrobbles elsewhere', () => {
    expect(freedEntries([inA, inB])).toBe(1)
  })
})
