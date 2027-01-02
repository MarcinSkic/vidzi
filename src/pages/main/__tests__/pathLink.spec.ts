import { describe, expect, it } from 'vitest'
import { canBeFileName, nameInPath, withFileName, withLocation, withToggledLink } from '../pathLink'

const linked = { fileName: 'a.mkv', location: 'F:\\Anime\\a.mkv', isLinked: true }

describe('nameInPath', () => {
  it('is the end of a path of a file', () => {
    expect(nameInPath('F:\\Anime\\a.mkv')).toBe('a.mkv')
    expect(nameInPath('\\\\nas\\films\\a.mkv')).toBe('a.mkv')
    expect(nameInPath('F:/a.mkv')).toBe('a.mkv')
    for (const location of [
      '',
      'F:\\Anime\\',
      'a.mkv',
      'https://example.com/a.mkv',
      'cdda:///H:/',
    ])
      expect(nameInPath(location), location).toBeNull()
  })
})

describe('closed chain', () => {
  it('changes the end of the path with the name', () => {
    expect(withFileName(linked, 'b.mkv').location).toBe('F:\\Anime\\b.mkv')
  })

  it('survives a name that is emptied or has a slash while typing', () => {
    const typed = ['', 'x', 'x\\', 'x\\y', 'x', 'x.mkv'].reduce(withFileName, linked)
    expect(typed).toEqual({ ...linked, fileName: 'x.mkv', location: 'F:\\Anime\\x.mkv' })
  })

  it('takes the name from the path, but not from an empty one or a folder', () => {
    expect(withLocation(linked, 'G:\\New\\b.mkv').fileName).toBe('b.mkv')
    expect(withLocation(linked, '').fileName).toBe('a.mkv')
    const folder = withLocation(linked, 'G:\\New\\')
    expect(folder.fileName).toBe('a.mkv')
    expect(withFileName(folder, 'c.mkv').location).toBe('G:\\New\\c.mkv')
  })
})

describe('open chain', () => {
  const unlinked = withToggledLink(linked)

  it('changes the fields separately', () => {
    expect(withFileName(unlinked, 'b.mkv').location).toBe(linked.location)
    expect(withLocation(unlinked, 'G:\\b.mkv').fileName).toBe('a.mkv')
  })

  it('takes the name from the path when closed again', () => {
    expect(withToggledLink(withFileName(unlinked, 'b.mkv'))).toEqual(linked)
  })
})

describe('canBeFileName', () => {
  it('follows the rules of Windows', () => {
    expect(canBeFileName('Ep. 1 #2.mkv')).toBe(true)
    for (const name of ['a\\b', 'a/b', 'what?', '..', ' '])
      expect(canBeFileName(name), name).toBe(false)
  })
})
