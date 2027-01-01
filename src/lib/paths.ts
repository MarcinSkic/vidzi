// The rules of `discord/presence.rs` for paths, which must give the same answers here. The window uses
// them to tell in advance what Rust would refuse, to find the entry of a file (to edit or remove it),
// to see whether an entry is used elsewhere, and to count the files of a folder. What may be saved
// and shown is still decided by Rust.

/** Characters that no file or folder name on Windows contains. */
const FORBIDDEN_IN_NAMES = /[<>:"|?*]/

/**
 * Splits a full Windows path into its parts: `F:\Anime\a.mkv` → `F:`, `Anime`, `a.mkv`, and
 * `\\nas\films` → `\\`, `nas`, `films`. `/` counts as `\`. `null` for anything else, also for a path
 * with `.` or `..`, which may lead out of the folder it seems to be in.
 */
function pathParts(path: string): string[] | null {
  const unified = path.replaceAll('/', '\\')
  const names = unified.split('\\').filter(part => part !== '')
  let root = '\\\\'
  if (unified.startsWith(root)) {
    // At least a server and a share; three `\` are not a network path.
    if (unified.startsWith('\\\\\\') || names.length < 2)
      return null
  }
  else {
    // `F:a.mkv` is relative to the current folder of that drive.
    if (!/^[a-z]:\\/i.test(unified))
      return null
    root = names.shift() ?? ''
  }
  return names.every(isPlainName)
    ? [root, ...names]
    : null
}

/** Not `.` or `..`, also when written as `.. ` or `...`: Windows drops dots and spaces at the end. */
function isPlainName(name: string): boolean {
  return /[^. ]/.test(name) && !FORBIDDEN_IN_NAMES.test(name)
}

/** Whole parts are compared, so `F:\Anime2` does not start with `F:\Anime`. */
function startsWith(path: string[], start: string[]): boolean {
  return start.every((part, index) => part.toLowerCase() === path[index]?.toLowerCase())
}

/** Whether both lead to the same folder or file: letter case, `/` and a final `\` do not matter. */
export function isSamePath(a: string, b: string): boolean {
  const partsA = pathParts(a)
  const partsB = pathParts(b)
  return partsA !== null && partsB !== null && partsA.length === partsB.length && startsWith(partsA, partsB)
}

/**
 * The name of the file that the path leads to, `null` when it may lead to a folder: only the text of
 * the path tells, so a name needs an extension.
 */
export function fileNameOf(path: string): string | null {
  if (/[\\/]$/.test(path))
    return null
  const name = pathParts(path)?.at(-1) ?? ''
  const dot = name.lastIndexOf('.')
  const hasNameAndExtension = dot !== -1 && name.slice(0, dot).trim() !== '' && dot < name.length - 1
  return hasNameAndExtension
    ? name
    : null
}

/**
 * The folders that a file is in, from the nearest one, for choosing which to put on the list. Without
 * the ones Rust would refuse, and without the whole drive, unless the file is directly on it.
 */
export function foldersOf(path: string): string[] {
  const parts = pathParts(path)
  if (parts === null || fileNameOf(path) === null)
    return []
  const [root = '', ...names] = parts.slice(0, -1)
  // Windows drops spaces and dots at the end of a name, so Rust does not take such a folder.
  const firstRefused = names.findIndex(name => /[. ]$/.test(name))
  const usable = firstRefused === -1
    ? names
    : names.slice(0, firstRefused)
  const isNetwork = root === '\\\\'
  // A server alone is not a folder; its first one is the share.
  const shortest = isNetwork
    ? 2
    : 1
  const folders: string[] = []
  for (let length = usable.length; length >= shortest; length--) {
    const joined = usable.slice(0, length).join('\\')
    folders.push(isNetwork
      ? `${root}${joined}`
      : `${root}\\${joined}`)
  }
  return names.length === 0 && !isNetwork
    ? [`${root}\\`]
    : folders
}

/** Whether the path is one of a file in the folder or its subfolders. */
export function isFileInFolder(path: string, folder: string): boolean {
  const file = pathParts(path)
  const start = pathParts(folder)
  return fileNameOf(path) !== null && file !== null && start !== null
    && file.length > start.length && startsWith(file, start)
}
