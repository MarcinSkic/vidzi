import type { LinkedFields } from './pathLink'
import type { Filters, ScrobbleChanges, ScrobbleTarget } from '@/types/query'
import type { OwnEntry, ScrobbleModel, TargetSummary } from '@/types/scrobbles'
import { isSamePath } from '@/lib/paths'
import { nameInPath } from './pathLink'

/** The row whose menu was used: one scrobble in History, or all the plays counted in a row of Files. */
export type SelectedRow
  = | { kind: 'scrobble', scrobble: ScrobbleModel }
    | { kind: 'file', fileName: string, filters: Filters }

export interface ScrobbleDraft extends LinkedFields {
  title: string
  // Asked only when the scrobbles have different ones, which otherwise stay as they are.
  shouldReplaceTitles: boolean
  shouldReplaceLocations: boolean
}

/** Whether the chosen scrobbles differ, so that there is no single value to edit. */
export interface Differences {
  hasSeveralTitles: boolean
  hasSeveralLocations: boolean
}

export function fileNameOfRow(row: SelectedRow): string {
  return row.kind === 'file'
    ? row.fileName
    : row.scrobble.fileName
}

/** The most that can be changed from this row: for a scrobble, also those that match it. */
export function widestTarget(row: SelectedRow): ScrobbleTarget {
  return row.kind === 'file'
    ? { kind: 'file', fileName: row.fileName, filters: row.filters }
    : { kind: 'matching', fileName: row.scrobble.fileName, title: row.scrobble.title }
}

export function targetOf(row: SelectedRow, includesMatching: boolean): ScrobbleTarget {
  return row.kind === 'scrobble' && !includesMatching
    ? { kind: 'one', id: row.scrobble.id }
    : widestTarget(row)
}

/** The files with their own AniList entry among the chosen scrobbles. */
export function chosenEntries(row: SelectedRow, summary: TargetSummary, includesMatching: boolean): OwnEntry[] {
  if (row.kind === 'file' || includesMatching)
    return summary.ownEntries
  const { fileName, location } = row.scrobble
  // The numbers in the summary are about all the matching scrobbles, not about this one.
  const renamable = location?.endsWith(`\\${fileName}`)
    ? 1
    : 0
  return summary.ownEntries
    .filter(entry => location !== null && isSamePath(entry.path, location))
    .map(entry => ({ ...entry, count: 1, renamable }))
}

/**
 * Whether the filters can leave out some plays of a file. A regex can, too: it also matches paths, and
 * plays with the same file name can have different ones, or none.
 */
export function canFiltersSplitFile(filters: Filters): boolean {
  return Boolean(filters.fileRegex || filters.fromDate || filters.toDate || filters.excludeImported)
}

export function initialDraft(row: SelectedRow, summary: TargetSummary): ScrobbleDraft {
  const { title, location } = row.kind === 'scrobble'
    ? row.scrobble
    : summary
  const fileName = fileNameOfRow(row)
  return {
    fileName,
    ownName: fileName,
    title: title ?? '',
    location: location ?? '',
    isLinked: location === null
      ? row.kind === 'file' && summary.canRenameInPath
      : nameInPath(location) === fileName,
    shouldReplaceTitles: false,
    shouldReplaceLocations: false,
  }
}

/** The text to save, or `null` when it stays as it was. */
function changedText(text: string, initial: string): string | null {
  const trimmed = text.trim()
  return text === initial || trimmed === initial
    ? null
    : trimmed
}

/** Only what the user has changed, so that e.g. a new file name leaves different titles alone. */
export function changesOf(
  draft: ScrobbleDraft,
  initial: ScrobbleDraft,
  { hasSeveralTitles, hasSeveralLocations }: Differences,
): Omit<ScrobbleChanges, 'updateAnilist'> {
  const replacedTitle = draft.shouldReplaceTitles
    ? draft.title.trim()
    : null
  const replacedLocation = draft.shouldReplaceLocations
    ? draft.location.trim()
    : null
  const fileName = changedText(draft.fileName, initial.fileName)
  return {
    fileName,
    title: hasSeveralTitles
      ? replacedTitle
      : changedText(draft.title, initial.title),
    location: hasSeveralLocations
      ? replacedLocation
      : changedText(draft.location, initial.location),
    // One path already has the new name in the field; different ones get it in Rust, each at its end.
    renameInPath: hasSeveralLocations && !draft.shouldReplaceLocations && draft.isLinked && fileName !== null,
  }
}

export function countLabel(count: number): string {
  return count === 1
    ? '1 scrobble'
    : `${count.toLocaleString('en')} scrobbles`
}
