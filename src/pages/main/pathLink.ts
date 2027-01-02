// The chain between the name of a file and its path: while it is closed, the name is the end of the
// path, and a change of either changes the other.

export interface LinkedFields {
  fileName: string
  location: string
  isLinked: boolean
}

/** A path with a drive or a network one; an address or a name alone has no place for a file name. */
const FILE_PATH = /^(?:[a-z]:[\\/]|\\\\)/i

/** The rules of `is_file_name` in `discord/presence.rs`. */
const FORBIDDEN_IN_NAMES = /[<>:"|?*\\/]/

export function isFilePath(location: string): boolean {
  return FILE_PATH.test(location.trim())
}

/** What is after the last slash; `null` when that is nothing, or when it is not a path. */
export function nameInPath(location: string): string | null {
  const path = location.trim()
  if (!isFilePath(path))
    return null
  return path.slice(Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/')) + 1) || null
}

export function canBeFileName(name: string): boolean {
  return /[^. ]/.test(name) && !FORBIDDEN_IN_NAMES.test(name)
}

export function withFileName<T extends LinkedFields>(fields: T, fileName: string): T {
  const { location, isLinked } = fields
  const path = location.trim()
  if (!isLinked || !isFilePath(path))
    return { ...fields, fileName }
  // By the length of the old name, not by the last slash: one typed in the name must not stay in the
  // path after it is deleted.
  const folder = path.endsWith(`\\${fields.fileName}`) || path.endsWith(`/${fields.fileName}`)
    ? path.slice(0, path.length - fields.fileName.length)
    : path.slice(0, path.length - (nameInPath(path)?.length ?? 0))
  return { ...fields, fileName, location: `${folder}${fileName}` }
}

/** An emptied path, or one that ends with a folder, leaves the name as it is. */
export function withLocation<T extends LinkedFields>(fields: T, location: string): T {
  const fileName = fields.isLinked
    ? nameInPath(location)
    : null
  return { ...fields, location, fileName: fileName ?? fields.fileName }
}

/** Closing the chain takes the name from the path, which says where the file really is. */
export function withToggledLink<T extends LinkedFields>(fields: T): T {
  return withLocation({ ...fields, isLinked: !fields.isLinked }, fields.location)
}
