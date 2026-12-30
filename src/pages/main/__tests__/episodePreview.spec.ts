import { describe, expect, it } from 'vitest'
import { summarizeEpisodes } from '../episodePreview'

/** One file for each number, named after its place on the list. */
function summarize(...episodes: (number | null)[]) {
  return summarizeEpisodes({
    files: episodes.map((episode, index) => ({ name: `${index}.mkv`, episode })),
  })
}

describe('summarizeEpisodes', () => {
  it.each([
    [
      [1, 2, 3],
      '3 of 3 files, episodes 1–3',
    ],
    [
      [3],
      '1 of 1 file, episode 3',
    ],
    [
      [null],
      '0 of 1 file',
    ],
    [
      [10, 2, 1, null, 9],
      '4 of 5 files, episodes 1–2, 9–10',
    ],
    [
      [0, 0],
      '2 of 2 files, episode 0',
    ],
    [
      [1, 3, 5, 7, 9, 11, 13],
      '7 of 7 files, episodes 1, 3, 5, 7, 9 and 2 more',
    ],
    [[], 'No video files directly in this folder.'],
  ])('%j → %s', (episodes, text) => {
    expect(summarize(...episodes).text).toBe(text)
  })

  it('lists the files without a number, but not all of a long list', () => {
    expect(summarize(1, null, 2, null)).toMatchObject({
      withoutNumber: ['1.mkv', '3.mkv'],
      withoutNumberRest: 0,
    })

    const long = summarize(...Array.from<null>({ length: 13 }).fill(null))
    expect(long.withoutNumber).toHaveLength(10)
    expect(long.withoutNumberRest).toBe(3)
  })

  it('says which numbers are in several files', () => {
    expect(summarize(1, 2, null, null).repeated).toBeNull()
    expect(summarize(2, 1, 1, 2, 1, 3).repeated).toBe('1 (3 files), 2 (2 files)')
  })
})
