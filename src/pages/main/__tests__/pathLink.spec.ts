import { describe, expect, it } from 'vitest'
import { canBeFileName, nameInPath, withFileName, withHonestLink, withLocation, withToggledLink } from '../pathLink'

const linked = {
  fileName: 'a.mkv',
  ownName: 'a.mkv',
  location: 'F:\\Anime\\a.mkv',
  isLinked: true,
}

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
    expect(typed).toEqual({
      ...linked,
      fileName: 'x.mkv',
      ownName: 'x.mkv',
      location: 'F:\\Anime\\x.mkv',
    })
  })

  it('takes the name from the path, but not from an empty one or a folder', () => {
    expect(withLocation(linked, 'G:\\New\\b.mkv').fileName).toBe('b.mkv')
    expect(withLocation(linked, '').fileName).toBe('a.mkv')
    const folder = withLocation(linked, 'G:\\New\\')
    expect(folder.fileName).toBe('a.mkv')
    expect(withFileName(folder, 'c.mkv').location).toBe('G:\\New\\c.mkv')
  })
})

describe('path typed key by key with a closed chain', () => {
  /** Every beginning of the text, as it grows in the field. */
  const keys = (text: string) => Array.from(text, (_, index) => text.slice(0, index + 1))
  const type = (fields: typeof linked, text: string) => keys(text).reduce(withLocation, fields)
  const erase = (fields: typeof linked) => [
    '',
    ...keys(fields.location),
  ].reverse().slice(1).reduce(withLocation, fields)

  it('gives the old name for a folder and the new one for a file', () => {
    const folder = type(erase(linked), 'G:\\New\\')
    expect(folder).toEqual({ ...linked, location: 'G:\\New\\' })
    expect(type(erase(linked), 'G:\\New\\b.mkv').fileName).toBe('b.mkv')
  })

  it('gives the old name after it is erased, also in several edits', () => {
    expect(erase(linked)).toEqual({ ...linked, location: '' })
    expect(erase(type(erase(linked), 'G:\\New\\b.mkv')).fileName).toBe('a.mkv')
  })

  it('gives a name typed by hand in between', () => {
    const renamed = withFileName(type(erase(linked), 'G:\\New\\b.mkv'), 'c.mkv')
    expect(renamed.location).toBe('G:\\New\\c.mkv')
    expect(erase(renamed).fileName).toBe('c.mkv')
  })
})

describe('withHonestLink', () => {
  it('opens the chain only when the path ends with another name', () => {
    expect(withHonestLink(linked).isLinked).toBe(true)
    expect(withHonestLink({ ...linked, location: 'F:\\Anime\\' }).isLinked).toBe(true)
    expect(withHonestLink({ ...linked, location: '' }).isLinked).toBe(true)
    expect(withHonestLink({ ...linked, fileName: 'b.mkv' }).isLinked).toBe(false)
  })
})

describe('open chain', () => {
  const unlinked = withToggledLink(linked)

  it('changes the fields separately', () => {
    expect(withFileName(unlinked, 'b.mkv').location).toBe(linked.location)
    expect(withLocation(unlinked, 'G:\\b.mkv').fileName).toBe('a.mkv')
  })

  it('takes the name from the path when closed again', () => {
    expect(withToggledLink(withFileName(unlinked, 'b.mkv'))).toMatchObject({ fileName: 'a.mkv', location: linked.location, isLinked: true })
  })
})

describe('canBeFileName', () => {
  it('follows the rules of Windows', () => {
    expect(canBeFileName('Ep. 1 #2.mkv')).toBe(true)
    for (const name of ['a\\b', 'a/b', 'what?', '..', ' '])
      expect(canBeFileName(name), name).toBe(false)
  })
})
