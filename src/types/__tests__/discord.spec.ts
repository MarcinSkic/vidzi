import { describe, expect, it } from 'vitest'
import { discordConfigSchema } from '../discord'

describe('discordConfigSchema', () => {
  it.each([
    { enabled: false, folders: [] },
    {
      enabled: true,
      folders: [
        { path: 'F:\\Anime', shownText: 'fileName' },
        { path: '\\\\server\\share', shownText: 'title' },
      ],
    },
  ])('accepts what Rust sends: $folders.length folders', (payload) => {
    expect(discordConfigSchema.parse(payload)).toEqual(payload)
  })

  it('rejects the spelling of the database and a missing field', () => {
    const withFolder = (folder: unknown) => ({
      enabled: true,
      folders: [folder],
    })
    expect(discordConfigSchema.safeParse(withFolder({ path: 'F:\\Anime', shownText: 'file_name' })).success).toBe(false)
    expect(discordConfigSchema.safeParse(withFolder({ path: 'F:\\Anime' })).success).toBe(false)
    expect(discordConfigSchema.safeParse({ folders: [] }).success).toBe(false)
  })
})
