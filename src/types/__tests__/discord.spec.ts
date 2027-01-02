import { describe, expect, it } from 'vitest'
import { anilistEntrySchema, discordConfigSchema, discordFileSchema, folderPreviewSchema } from '../discord'

const entry = { id: 101633, title: 'BanG Dream! 2nd Season', coverUrl: 'https://s4.anilist.co/101633.jpg' }
const folder = {
  path: 'F:\\Anime',
  anilist: null,
  nameRegex: '',
  line1: '{{ anilist or file }}',
  line2: '',
  thumbnailSource: null,
}

describe('discordConfigSchema', () => {
  it.each([
    {
      enabled: false,
      pauseMinutes: 2,
      folders: [],
      files: [],
      defaultNameRegex: 'E(\\d+)',
    },
    {
      enabled: true,
      pauseMinutes: 2,
      folders: [
        folder,
        {
          ...folder,
          path: '\\\\server\\share',
          anilist: entry,
          line2: 'Episode {{ index }}',
          thumbnailSource: 'cover',
        },
        {
          ...folder,
          path: 'G:\\Anime',
          anilist: { ...entry, coverUrl: null },
        },
      ],
      files: [
        { path: 'H:\\OP.mkv', anilist: entry },
      ],
      defaultNameRegex: 'E(\\d+)',
    },
  ])('accepts what Rust sends: $folders.length folders', (payload) => {
    expect(discordConfigSchema.parse(payload)).toEqual(payload)
  })

  it('rejects a folder with a missing field', () => {
    const isAccepted = (row: unknown) =>
      discordConfigSchema.safeParse({
        enabled: true,
        pauseMinutes: 2,
        folders: [row],
        files: [],
        defaultNameRegex: '',
      }).success
    expect(isAccepted(folder)).toBe(true)
    expect(isAccepted({ ...folder, anilist: undefined })).toBe(false)
    expect(isAccepted({ ...folder, nameRegex: null })).toBe(false)
    expect(isAccepted({ ...folder, line1: undefined })).toBe(false)
    expect(isAccepted({ ...folder, line2: null })).toBe(false)
    expect(isAccepted({ ...folder, thumbnailSource: undefined })).toBe(false)
    expect(isAccepted({ ...folder, thumbnailSource: 'poster' })).toBe(false)
  })

  it.each([
    'enabled',
    'pauseMinutes',
    'folders',
    'files',
    'defaultNameRegex',
  ])('rejects settings without %s', (field) => {
    const config: Record<string, unknown> = {
      enabled: true,
      pauseMinutes: 2,
      folders: [],
      files: [],
      defaultNameRegex: '',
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

describe('folderPreviewSchema', () => {
  const file = {
    name: 'a - 02.mkv',
    index: 2,
    line1: 'BanG Dream!',
    line2: 'Episode 2',
  }
  const preview = {
    nameRegexError: null,
    line1Error: null,
    line2Error: null,
    groups: ['type'],
    files: [
      file,
      {
        name: 'OVA.mkv',
        index: null,
        line1: null,
        line2: null,
      },
    ],
  }

  it.each([
    preview,
    { ...preview, line2Error: 'unknown field "anlist"', files: [] },
  ])('accepts what Rust sends: $files.length files', (payload) => {
    expect(folderPreviewSchema.parse(payload)).toEqual(payload)
  })

  it.each(['name', 'index', 'line1', 'line2'])('rejects a file without %s', (field) => {
    const incomplete = { ...file, [field]: undefined }
    expect(folderPreviewSchema.safeParse({
      ...preview,
      files: [incomplete],
    }).success).toBe(false)
  })

  it.each([
    'nameRegexError',
    'line1Error',
    'line2Error',
    'groups',
    'files',
  ])('rejects an answer without %s', (field) => {
    expect(folderPreviewSchema.safeParse({ ...preview, [field]: undefined }).success).toBe(false)
  })
})
