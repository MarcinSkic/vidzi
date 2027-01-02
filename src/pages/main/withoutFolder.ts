/** Why the plays in Folders do not add up to all of them; `null` when they do. */
export function withoutFolderText(count: number): string | null {
  if (count === 0)
    return null
  return `${count.toLocaleString('en')} ${count === 1
    ? 'scrobble'
    : 'scrobbles'} without a folder`
}
