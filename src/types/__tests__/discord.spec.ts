import { describe, expect, it } from 'vitest'
import { anilistEntrySchema, discordConfigSchema, discordFileSchema, episodePreviewSchema } from '../discord'

const entry = { id: 101633, title: 'BanG Dream! 2nd Season', coverUrl: 'https://s4.anilist.co/101633.jpg' }
const folder = {
  path: 'F:\\Anime',
  shownText: 'fileName',
  anilist: null,
  episodeRegex: '',
}

describe('discordConfigSchema', () => {
  it.each([
    {
      enabled: false,
      folders: [],
      files: [],
      defaultEpisodeRegex: 'E(\\d+)',
    },
    {
      enabled: true,
      folders: [
        folder,
        {
          ...folder,
          path: '\\\\server\\share',
          shownText: 'title',
          anilist: entry,
        },
        {
          ...folder,
          path: 'G:\\Anime',
          shownText: 'anilist',
          anilist: { ...entry, coverUrl: null },
        },
        { ...folder, path: 'H:\\', shownText: 'perFile' },
      ],
      files: [
        { path: 'H:\\OP.mkv', anilist: entry },
      ],
      defaultEpisodeRegex: 'E(\\d+)',
    },
  ])('accepts what Rust sends: $folders.length folders', (payload) => {
    expect(discordConfigSchema.parse(payload)).toEqual(payload)
  })

  it('rejects the spelling of the database and a missing field', () => {
    const isAccepted = (row: unknown) =>
      discordConfigSchema.safeParse({
        enabled: true,
        folders: [row],
        files: [],
        defaultEpisodeRegex: '',
      }).success
    expect(isAccepted(folder)).toBe(true)
    expect(isAccepted({ ...folder, shownText: 'file_name' })).toBe(false)
    expect(isAccepted({ ...folder, shownText: undefined })).toBe(false)
    expect(isAccepted({ ...folder, anilist: undefined })).toBe(false)
    expect(isAccepted({ ...folder, episodeRegex: null })).toBe(false)
    expect(isAccepted({ ...folder, shownText: 'per_file' })).toBe(false)
  })

  it.each([
    'enabled',
    'folders',
    'files',
    'defaultEpisodeRegex',
  ])('rejects settings without %s', (field) => {
    const config: Record<string, unknown> = {
      enabled: true,
      folders: [],
      files: [],
      defaultEpisodeRegex: '',
    }
    expect(discordConfigSchema.safeParse(config).success).toBe(true)
    delete config[field]
    expect(discordConfigSchema.safeParse(config).success).toBe(false)
  })

  it('rejects a file without an entry', () => {
    expect(discordFileSchema.safeParse({ path: 'F:\\OP.mkv', anilist: null }).success).toBe(false)
  })
})

describe('anilistEntrySchema', () => {
  it('accepts an entry without a cover, but not without a title', () => {
    expect(anilistEntrySchema.parse({ ...entry, coverUrl: null }).coverUrl).toBeNull()
    expect(anilistEntrySchema.safeParse({ ...entry, title: null }).success).toBe(false)
  })
})

describe('episodePreviewSchema', () => {
  it.each([
    { files: [] },
    {
      files: [
        { name: 'a - 02.mkv', episode: 2 },
        { name: 'OVA.mkv', episode: null },
      ],
    },
  ])('accepts what Rust sends: $files.length files', (payload) => {
    expect(episodePreviewSchema.parse(payload)).toEqual(payload)
  })

  it('rejects a file without the field for the number', () => {
    expect(episodePreviewSchema.safeParse({
      files: [
        { name: 'OVA.mkv' },
      ],
    }).success).toBe(false)
  })
})
