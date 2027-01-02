import type { SelectedRow } from '../scrobbleSelection'
import type { ScrobbleModel, TargetSummary } from '@/types/scrobbles'
import { describe, expect, it } from 'vitest'
import { canFiltersSplitFile, changesOf, chosenEntries, countLabel, initialDraft, targetOf, widestTarget } from '../scrobbleSelection'

const scrobble: ScrobbleModel = {
  id: '0a1b2c3d-0000-0000-0000-000000000001',
  fileName: 'H:\\',
  title: 'Track 1',
  inRepeat: false,
  videoDuration: 90,
  scrobbleDuration: null,
  playedAt: null,
  createdAt: '2026-12-01T12:16:00.000Z',
  source: 'disc',
  location: null,
  live: null,
  player: null,
}
const historyRow: SelectedRow = { kind: 'scrobble', scrobble }
const filesRow: SelectedRow = {
  kind: 'file',
  fileName: 'H:\\',
  filters: { excludeImported: true },
}

const summary: TargetSummary = {
  count: 2,
  title: 'Track 1',
  hasSeveralTitles: false,
  location: null,
  hasSeveralLocations: false,
  canRenameInPath: false,
  ownEntries: [],
}
const same = { hasSeveralTitles: false, hasSeveralLocations: false }
const unchanged = {
  fileName: null,
  title: null,
  location: null,
  renameInPath: false,
}

describe('targetOf', () => {
  it('reaches one scrobble of History, or also those that match it', () => {
    const matching = { kind: 'matching', fileName: 'H:\\', title: 'Track 1' }
    expect(targetOf(historyRow, false)).toEqual({ kind: 'one', id: scrobble.id })
    expect(targetOf(historyRow, true)).toEqual(matching)
    expect(widestTarget(historyRow)).toEqual(matching)
  })

  it('reaches the plays counted in the row of Files', () => {
    expect(targetOf(filesRow, false)).toEqual({
      kind: 'file',
      fileName: 'H:\\',
      filters: { excludeImported: true },
    })
  })
})

describe('canFiltersSplitFile', () => {
  it('is true for every filter, also a regex, which can match only some of the paths', () => {
    expect(canFiltersSplitFile({})).toBe(false)
    expect(canFiltersSplitFile({
      fileRegex: null,
      fromDate: null,
      toDate: null,
      excludeImported: false,
    })).toBe(false)
    expect(canFiltersSplitFile({ fileRegex: 'H' })).toBe(true)
    expect(canFiltersSplitFile({ fromDate: '2026-12-01T00:00:00.000Z' })).toBe(true)
    expect(canFiltersSplitFile({ excludeImported: true })).toBe(true)
  })
})

describe('changesOf', () => {
  const initial = initialDraft(historyRow, summary)

  it('has only what was changed, trimmed', () => {
    expect(changesOf(initial, initial, same)).toEqual(unchanged)
    expect(changesOf({ ...initial, fileName: 'H:\\ ' }, initial, same)).toEqual(unchanged)
    expect(changesOf({ ...initial, fileName: ' song.flac ' }, initial, same)).toEqual({ ...unchanged, fileName: 'song.flac' })
    expect(changesOf({ ...initial, location: ' F:\\a.mkv' }, initial, same)).toEqual({ ...unchanged, location: 'F:\\a.mkv' })
  })

  it('removes a title with an empty one', () => {
    expect(changesOf({ ...initial, title: '' }, initial, same)).toEqual({ ...unchanged, title: '' })
  })

  it('leaves different titles and paths alone until asked to replace them', () => {
    const several = { hasSeveralTitles: true, hasSeveralLocations: true }
    const files = initialDraft(filesRow, {
      ...summary,
      title: null,
      ...several,
      canRenameInPath: true,
    })
    expect(files).toMatchObject({ title: '', location: '', isLinked: true })
    expect(changesOf({ ...files, title: 'X', location: 'X' }, files, several)).toEqual(unchanged)
    expect(changesOf({ ...files, shouldReplaceTitles: true, shouldReplaceLocations: true }, files, several))
      .toEqual({ ...unchanged, title: '', location: '' })
  })

  it('renames in different paths only with the closed chain', () => {
    const several = { hasSeveralTitles: false, hasSeveralLocations: true }
    const files = initialDraft(filesRow, {
      ...summary,
      ...several,
      canRenameInPath: true,
    })
    const renamed = { ...files, fileName: 'b.mkv' }
    expect(changesOf(renamed, files, several).renameInPath).toBe(true)
    expect(changesOf({ ...renamed, isLinked: false }, files, several).renameInPath).toBe(false)
    expect(changesOf({ ...renamed, shouldReplaceLocations: true }, files, several).renameInPath).toBe(false)
  })
})

describe('initialDraft', () => {
  it('closes the chain only when the path ends with the name', () => {
    const isLinked = (fileName: string, location: string | null) =>
      initialDraft({
        kind: 'scrobble',
        scrobble: { ...scrobble, fileName, location },
      }, summary).isLinked
    expect(isLinked('a.mkv', 'F:\\a.mkv')).toBe(true)
    expect(isLinked('b.mkv', 'F:\\a.mkv')).toBe(false)
    expect(isLinked('H:\\', 'cdda:///H:\\')).toBe(false)
    expect(isLinked('a.mkv', null)).toBe(false)
  })
})

describe('chosenEntries', () => {
  const entry = {
    path: 'F:\\a.mkv',
    count: 3,
    total: 4,
    renamable: 3,
  }
  const other = { ...entry, path: 'G:\\a.mkv' }
  const all = {
    ...summary,
    ownEntries: [entry, other],
  }
  const row: SelectedRow = {
    kind: 'scrobble',
    scrobble: { ...scrobble, fileName: 'A.mkv', location: 'f:\\A.mkv' },
  }

  it('has only the file of a single scrobble', () => {
    expect(chosenEntries(row, all, false)).toEqual([
      { ...entry, count: 1, renamable: 1 },
    ])
    const renamed: SelectedRow = {
      kind: 'scrobble',
      scrobble: { ...row.scrobble, fileName: 'b.mkv' },
    }
    expect(chosenEntries(renamed, all, false)[0]?.renamable).toBe(0)
    expect(chosenEntries(row, all, true)).toEqual([entry, other])
    expect(chosenEntries(filesRow, all, false)).toEqual([entry, other])
  })
})

describe('countLabel', () => {
  it('knows the singular', () => {
    expect(countLabel(1)).toBe('1 scrobble')
    expect(countLabel(1200)).toBe('1,200 scrobbles')
  })
})
