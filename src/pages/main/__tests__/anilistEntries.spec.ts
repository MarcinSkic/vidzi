import type { EntryOwner } from '../anilistEntries'
import type { AnilistEntry } from '@/types/discord'
import { describe, expect, it } from 'vitest'
import { isUsedElsewhere, withSavedTitle } from '../anilistEntries'

const saved: AnilistEntry = { id: 1, title: 'Corrected', coverUrl: 'https://s4.anilist.co/old.jpg' }
const ofFile: AnilistEntry = { id: 3, title: 'Corrected too', coverUrl: null }
const owners: EntryOwner[] = [
  { path: 'F:\\Music', anilist: null },
  { path: 'F:\\Anime', anilist: saved },
  { path: 'F:\\Anime\\OP.mkv', anilist: ofFile },
]

describe('withSavedTitle', () => {
  it('keeps the saved title of an entry in use, with the fetched cover', () => {
    const fetched = { id: 1, title: 'From AniList', coverUrl: 'https://s4.anilist.co/new.jpg' }
    expect(withSavedTitle(fetched, owners)).toEqual({ ...fetched, title: 'Corrected' })
    expect(withSavedTitle({ ...fetched, id: 3 }, owners).title).toBe('Corrected too')
  })

  it('changes nothing in an entry that nothing has', () => {
    const fetched = { id: 2, title: 'From AniList', coverUrl: null }
    expect(withSavedTitle(fetched, owners)).toEqual(fetched)
    expect(withSavedTitle(fetched, [])).toEqual(fetched)
  })
})

describe('isUsedElsewhere', () => {
  it('does not count the folder itself', () => {
    expect(isUsedElsewhere(1, 'F:\\Anime', owners)).toBe(false)
    expect(isUsedElsewhere(1, 'F:\\Music', owners)).toBe(true)
    expect(isUsedElsewhere(2, 'F:\\Music', owners)).toBe(false)
  })

  it('does not count the file itself, also in another letter case', () => {
    expect(isUsedElsewhere(3, 'f:/anime/op.mkv', owners)).toBe(false)
    expect(isUsedElsewhere(3, 'F:\\Anime', owners)).toBe(true)
    expect(isUsedElsewhere(1, 'F:\\Anime\\OP.mkv', owners)).toBe(true)
  })
})
