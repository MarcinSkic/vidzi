import type { PreviewFile } from '@/types/discord'
import { describe, expect, it } from 'vitest'
import { summarizePreview, usesField } from '../folderPreview'

const LINE1 = '{{ anilist }}'
const EPISODE = 'Episode {{ index }}'

/** One file for each number, named after its place on the list. */
function numbered(...numbers: (number | null)[]): PreviewFile[] {
  return numbers.map((index, place) => ({
    name: `${place}.mkv`,
    index,
    line1: 'Anime',
    line2: index === null
      ? null
      : `Episode ${index}`,
  }))
}

const hidden: PreviewFile = {
  name: 'hidden.mkv',
  index: 1,
  line1: null,
  line2: null,
}

describe('summarizePreview', () => {
  it.each([
    [
      [1, 2, 3],
      'Episode numbers in 3 of 3 files: 1–3',
    ],
    [
      [3],
      'Episode numbers in 1 of 1 file: 3',
    ],
    [
      [null],
      'Episode numbers in 0 of 1 file',
    ],
    [
      [10, 2, 1, null, 9],
      'Episode numbers in 4 of 5 files: 1–2, 9–10',
    ],
    [
      [0, 0],
      'Episode numbers in 2 of 2 files: 0',
    ],
    [
      [1, 3, 5, 7, 9, 11, 13],
      'Episode numbers in 7 of 7 files: 1, 3, 5, 7, 9 and 2 more',
    ],
  ])('%j → %s', (numbers, text) => {
    expect(summarizePreview(numbered(...numbers), LINE1, EPISODE).numbers).toBe(text)
  })

  it('says which numbers are in several files', () => {
    expect(summarizePreview(numbered(1, 2, null, null), LINE1, EPISODE).repeated).toBeNull()
    expect(summarizePreview(numbered(2, 1, 1, 2, 1, 3), LINE1, EPISODE).repeated).toBe('1 (3 files), 2 (2 files)')
  })

  it('says nothing about numbers when no line uses them', () => {
    expect(summarizePreview(numbered(1, 1), LINE1, '')).toMatchObject({ numbers: null, repeated: null })
    expect(summarizePreview(numbered(1, 1), '{{ index }}. {{ file }}', '').repeated).toBe('1 (2 files)')
  })

  it('counts the files that show something', () => {
    expect(summarizePreview([
      ...numbered(1, 2),
      hidden,
    ], LINE1, '').text).toBe('2 of 3 files would be shown.')
    expect(summarizePreview([], LINE1, EPISODE)).toEqual({
      text: 'No video files directly in this folder.',
      numbers: null,
      repeated: null,
      files: [],
      rest: 0,
    })
  })

  it('puts files with something missing first, so that the limit does not hide them', () => {
    const files = [
      ...numbered(...Array.from({ length: 11 }, (_, index) => index), null),
      hidden,
    ]
    const names = (line2: string) => summarizePreview(files, LINE1, line2).files.map(file => file.name)
    expect(names(EPISODE).slice(0, 3)).toEqual(['hidden.mkv', '11.mkv', '0.mkv'])
    expect(names(EPISODE)).toHaveLength(10)
    expect(summarizePreview(files, LINE1, EPISODE).rest).toBe(3)
    // Without a second line nothing is missing in the file without a number.
    expect(names('').slice(0, 2)).toEqual(['hidden.mkv', '0.mkv'])
  })
})

describe('usesField', () => {
  it.each([
    '{{ index }}',
    '{{index-12}}',
    'Episode {{ "%02d"|format(index) }}',
    '{% if index %}yes{% endif %}',
    `Don't {{ index }} isn't`,
  ])('finds it in %s', (template) => {
    expect(usesField(template, 'index')).toBe(true)
  })

  it.each([
    '',
    'index',
    '{{ file }} index {{ title }}',
    '{{ \'index\' }}',
    '{{ my_index }}',
    '{{ loop.index }}',
  ])('does not find it in "%s"', (template) => {
    expect(usesField(template, 'index')).toBe(false)
  })

  it.each([
    ['{{ file|title }}', false],
    ['{{ file | title }}', false],
    ['{{ title|title }}', true],
    ['{{ file|default(title) }}', true],
  ])('does not take a filter for a field: %s', (template, isUsed) => {
    expect(usesField(template, 'title')).toBe(isUsed)
  })
})
