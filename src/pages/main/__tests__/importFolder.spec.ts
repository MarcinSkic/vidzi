import { afterEach, describe, expect, it, vi } from 'vitest'
import { loadImportFolder, parentDirectory, saveImportFolder } from '../importFolder'

vi.mock('@/services/tauri', () => ({
  logError: vi.fn(),
}))

describe('parentDirectory', () => {
  it.each([
    ['C:\\Users\\me\\a.csv', 'C:\\Users\\me'],
    ['C:\\a.csv', 'C:\\'],
    ['C:/exports/a.csv', 'C:/exports'],
    ['c:/a.csv', 'c:/'],
    ['\\\\nas\\share\\a.csv', '\\\\nas\\share'],
    ['\\a.csv', '\\'],
    ['a.csv', null],
    ['', null],
  ])('%s -> %s', (path, expected) => {
    expect(parentDirectory(path)).toBe(expected)
  })
})

describe('import folder', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('remembers the folder of the picked file', () => {
    const stored = new Map<string, string>()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => stored.get(key) ?? null,
      setItem: (key: string, value: string) => stored.set(key, value),
    })
    expect(loadImportFolder()).toBeNull()
    saveImportFolder('D:\\exports\\a.csv')
    expect(loadImportFolder()).toBe('D:\\exports')
  })

  it('does not throw when the storage is unavailable', () => {
    const unavailable = () => {
      throw new Error('denied')
    }
    vi.stubGlobal('localStorage', { getItem: unavailable, setItem: unavailable })
    expect(loadImportFolder()).toBeNull()
    expect(() => saveImportFolder('D:\\a.csv')).not.toThrow()
  })
})
