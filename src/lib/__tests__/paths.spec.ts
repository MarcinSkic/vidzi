import { describe, expect, it } from 'vitest'
import { fileNameOf, foldersOf, isFileInFolder, isSamePath } from '../paths'

// The cases of the tests in `discord/presence.rs`, which has to give the same answers.

describe('isSamePath', () => {
  it.each([
    ['F:\\Anime\\a.mkv', 'f:/ANIME//A.MKV'],
    ['F:\\Żółć', 'F:\\żÓŁĆ\\'],
    ['F:\\', 'f:/'],
    ['\\\\nas\\films\\a.mkv', '//NAS/films/a.mkv'],
  ])('%s is %s', (a, b) => {
    expect(isSamePath(a, b)).toBe(true)
  })

  it.each([
    ['F:\\Anime\\a.mkv', 'F:\\Anime'],
    ['F:\\Anime', 'F:\\Anime\\a.mkv'],
    ['F:\\a.mkv', 'D:\\a.mkv'],
    ['F:\\films\\a.mkv', '\\\\F\\films\\a.mkv'],
    // Not usable, so not even the same as itself.
    ['F:\\Anime\\..\\a.mkv', 'F:\\Anime\\..\\a.mkv'],
    ['', ''],
  ])('%s is not %s', (a, b) => {
    expect(isSamePath(a, b)).toBe(false)
  })
})

describe('isFileInFolder', () => {
  it.each([
    ['F:\\Anime\\a.mkv', 'F:\\Anime'],
    ['f:/ANIME/Show/S01/Ep.01.mkv', 'F:\\Anime\\'],
    ['F:\\a.mkv', 'F:\\'],
    ['F:\\ŻÓŁĆ\\a.mkv', 'F:\\żółć'],
    ['\\\\NAS\\films\\a.mkv', '//nas/films/'],
  ])('%s is in %s', (path, folder) => {
    expect(isFileInFolder(path, folder)).toBe(true)
  })

  it.each([
    ['F:\\Anime2\\a.mkv', 'F:\\Anime'],
    ['F:\\Other\\Anime\\a.mkv', 'F:\\Anime'],
    ['F:\\Anime.mkv', 'F:\\Anime.mkv'],
    ['D:\\Anime\\a.mkv', 'F:\\Anime'],
    ['\\\\F\\Anime\\a.mkv', 'F:\\Anime'],
    ['\\\\nas\\private\\a.mkv', '\\\\nas\\films'],
    ['F:\\Anime\\Show', 'F:\\Anime'],
    ['F:\\Anime\\a.mkv', 'Anime'],
  ])('%s is not in %s', (path, folder) => {
    expect(isFileInFolder(path, folder)).toBe(false)
  })
})

describe('fileNameOf', () => {
  it('takes the last part of the path', () => {
    expect(fileNameOf('F:/Anime/Ep.01.mkv')).toBe('Ep.01.mkv')
    expect(fileNameOf('\\\\nas\\films\\a.mkv')).toBe('a.mkv')
  })

  it.each([
    'F:\\Anime\\..\\Private\\a.mkv',
    'F:\\Anime\\.. \\Private\\a.mkv',
    'F:\\Anime\\...\\a.mkv',
    'F:\\Anime\\.\\a.mkv',
    '\\\\?\\F:\\Anime\\a.mkv',
    '\\\\.\\F:\\Anime\\a.mkv',
    '\\\\\\nas\\films\\a.mkv',
    'F:\\Anime\\a.mkv:stream',
    'F:Anime\\a.mkv',
    '\\Anime\\a.mkv',
    'https://example.com/a.mkv',
    'a.mkv',
    '',
    'F:\\Anime\\Show 1.5\\',
    'F:\\Anime\\Show',
    'F:\\Anime\\Show.',
    'F:\\Anime\\.mkv',
    'F:\\',
  ])('%s is not a file that can be used', (path) => {
    expect(fileNameOf(path)).toBeNull()
  })
})

describe('foldersOf', () => {
  it.each([
    [
      'F:\\Anime\\Show\\S1\\a.mkv',
      ['F:\\Anime\\Show\\S1', 'F:\\Anime\\Show', 'F:\\Anime'],
    ],
    [
      'F:/Anime/a.mkv',
      ['F:\\Anime'],
    ],
    [
      'F:\\a.mkv',
      ['F:\\'],
    ],
    [
      '\\\\nas\\films\\Show\\a.mkv',
      ['\\\\nas\\films\\Show', '\\\\nas\\films'],
    ],
    // Rust refuses folders with a name like this, but not the ones above it
    [
      'F:\\Anime\\Show.\\S1\\a.mkv',
      ['F:\\Anime'],
    ],
    ['F:\\Show \\a.mkv', []],
    ['F:\\Anime\\', []],
    ['https://example.com/a.mkv', []],
  ])('%s', (path, expected) => {
    expect(foldersOf(path)).toEqual(expected)
  })
})
