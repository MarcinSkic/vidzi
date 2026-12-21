import { readStored, writeStored } from '@/lib/storage'

const STORAGE_KEY = 'csvImportFolder'

/** The folder of a Windows file path; `null` when the path has none. */
export function parentDirectory(path: string): string | null {
  const separator = Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/'))
  if (separator < 0)
    return null
  const directory = path.slice(0, separator)
  // `C:` alone means the current folder of that drive, so the root keeps its separator.
  return directory === '' || /^[a-z]:$/i.test(directory)
    ? path.slice(0, separator + 1)
    : directory
}

export function loadImportFolder(): string | null {
  return readStored(STORAGE_KEY)
}

export function saveImportFolder(filePath: string): void {
  const folder = parentDirectory(filePath)
  if (folder !== null)
    writeStored(STORAGE_KEY, folder)
}
