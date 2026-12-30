import type { AnilistEntry, DiscordFolder } from '@/types/discord'
import { describe, expect, it } from 'vitest'
import { isUsedElsewhere, withSavedTitle } from '../anilistEntries'

const saved: AnilistEntry = { id: 1, title: 'Corrected', coverUrl: 'https://s4.anilist.co/old.jpg' }
const folders: DiscordFolder[] = [
  {
    path: 'F:\\Music',
    shownText: 'title',
    anilist: null,
    episodeRegex: '',
  },
  // Shows the file name now, but keeps its entry.
  {
    path: 'F:\\Anime',
    shownText: 'fileName',
    anilist: saved,
    episodeRegex: '',
  },
]

describe('withSavedTitle', () => {
  it('keeps the saved title of an entry that a folder has, with the fetched cover', () => {
    const fetched = { id: 1, title: 'From AniList', coverUrl: 'https://s4.anilist.co/new.jpg' }
    expect(withSavedTitle(fetched, folders)).toEqual({ ...fetched, title: 'Corrected' })
  })

  it('changes nothing in an entry that no folder has', () => {
    const fetched = { id: 2, title: 'From AniList', coverUrl: null }
    expect(withSavedTitle(fetched, folders)).toEqual(fetched)
    expect(withSavedTitle(fetched, [])).toEqual(fetched)
  })
})

describe('isUsedElsewhere', () => {
  it('does not count the folder itself', () => {
    expect(isUsedElsewhere(1, 'F:\\Anime', folders)).toBe(false)
    expect(isUsedElsewhere(1, 'F:\\Music', folders)).toBe(true)
    expect(isUsedElsewhere(2, 'F:\\Music', folders)).toBe(false)
  })
})
