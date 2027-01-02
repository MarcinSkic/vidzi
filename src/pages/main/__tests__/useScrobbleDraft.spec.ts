import type { SelectedRow } from '../scrobbleSelection'
import type { ScrobbleModel, TargetSummary } from '@/types/scrobbles'
import { describe, expect, it } from 'vitest'
import { ref } from 'vue'
import { useScrobbleDraft } from '../useScrobbleDraft'

const OLD_PATH = 'F:\\Anime\\a.mkv'
const NEW_PATH = 'G:\\New\\b.mkv'

const scrobble: ScrobbleModel = {
  id: '0a1b2c3d-0000-0000-0000-000000000001',
  fileName: 'a.mkv',
  title: null,
  inRepeat: false,
  videoDuration: 90,
  scrobbleDuration: null,
  playedAt: null,
  createdAt: '2026-12-01T12:16:00.000Z',
  source: 'file',
  location: OLD_PATH,
  live: null,
  player: null,
}
const filesRow: SelectedRow = { kind: 'file', fileName: 'a.mkv', filters: {} }
const differentPaths: TargetSummary = {
  count: 3,
  title: null,
  hasSeveralTitles: false,
  location: null,
  hasSeveralLocations: true,
  canRenameInPath: true,
  ownEntries: [],
}
const nothing = {
  fileName: null,
  title: null,
  location: null,
  renameInPath: false,
}
const replaced = { ...nothing, fileName: 'b.mkv', location: NEW_PATH }

/** The dialog opened for a row; `isWidest` is the checkbox "Also change…". */
function opened(row: SelectedRow, summary = differentPaths) {
  const isWidest = ref(row.kind === 'file')
  const fields = useScrobbleDraft(() => ({
    summary,
    isWidest: isWidest.value,
    ownEntries: summary.ownEntries,
    config: null,
  }))
  fields.start(row, summary)
  return { isWidest, ...fields }
}

function openedHistory(changed: Partial<ScrobbleModel> = {}, summary = differentPaths) {
  return opened({
    kind: 'scrobble',
    scrobble: {
      ...scrobble,
      ...changed,
    },
  }, summary)
}

describe('path typed before "Also change…"', () => {
  it('replaces all the paths, and stays when the checkbox is off again', () => {
    const { isWidest, draft, changes, setLocation } = openedHistory()
    setLocation(NEW_PATH)
    expect(changes.value).toEqual(replaced)
    for (const isOn of [true, false, true]) {
      isWidest.value = isOn
      expect(changes.value).toEqual(replaced)
    }
    expect(draft.value.shouldReplaceLocations).toBe(true)
  })

  it('goes away with its name when "replace all" is turned off', () => {
    const { isWidest, draft, changes, setLocation, setReplacesLocations } = openedHistory()
    setLocation(NEW_PATH)
    isWidest.value = true
    setReplacesLocations(false)
    expect(changes.value).toEqual(nothing)
    isWidest.value = false
    expect(draft.value).toMatchObject({ fileName: 'a.mkv', location: OLD_PATH, isLinked: true })
    isWidest.value = true
    expect(draft.value.shouldReplaceLocations).toBe(false)
  })

  it('leaves a name typed by hand, and the chain opens when the path is back', () => {
    const { isWidest, draft, changes, setFileName, setLocation, setReplacesLocations } = openedHistory()
    setLocation(NEW_PATH)
    setFileName('c.mkv')
    isWidest.value = true
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', location: 'G:\\New\\c.mkv' })
    setReplacesLocations(false)
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', renameInPath: true })

    isWidest.value = false
    expect(draft.value).toMatchObject({ fileName: 'c.mkv', location: OLD_PATH, isLinked: false })
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv' })
  })

  it('gives way to the path renamed by the chain before it', () => {
    const { isWidest, draft, changes, setFileName, setLocation, setReplacesLocations } = openedHistory()
    setFileName('c.mkv')
    setLocation('G:\\New\\c.mkv')
    isWidest.value = true
    setReplacesLocations(false)
    isWidest.value = false
    expect(draft.value.isLinked).toBe(true)
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', location: 'F:\\Anime\\c.mkv' })
  })

  it('is not one typed back to what it was', () => {
    const { isWidest, draft, setLocation } = openedHistory()
    setLocation(NEW_PATH)
    setLocation(OLD_PATH)
    isWidest.value = true
    expect(draft.value.shouldReplaceLocations).toBe(false)
  })

  it('needs no question when all have the same path', () => {
    const same = { ...differentPaths, location: OLD_PATH, hasSeveralLocations: false }
    const { isWidest, draft, changes, setLocation } = openedHistory({}, same)
    setLocation(NEW_PATH)
    isWidest.value = true
    expect(draft.value.shouldReplaceLocations).toBe(false)
    expect(changes.value).toEqual(replaced)
  })
})

describe('name typed before "Also change…"', () => {
  it('goes to the end of each path, and of the one path when the checkbox is off again', () => {
    const { isWidest, draft, changes, setFileName } = openedHistory()
    const one = { ...nothing, fileName: 'c.mkv', location: 'F:\\Anime\\c.mkv' }
    setFileName('c.mkv')
    expect(changes.value).toEqual(one)
    isWidest.value = true
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', renameInPath: true })
    isWidest.value = false
    expect(changes.value).toEqual(one)
    expect(draft.value.isLinked).toBe(true)
  })

  it('is not lost by turning "replace all" on and off', () => {
    const { isWidest, changes, setFileName, setReplacesLocations } = openedHistory()
    isWidest.value = true
    setFileName('c.mkv')
    setReplacesLocations(true)
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', location: 'F:\\Anime\\c.mkv' })
    setReplacesLocations(false)
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', renameInPath: true })
  })

  it.each<[string, (fields: ReturnType<typeof openedHistory>) => void]>([
    [
      'the path corrected by hand',
      ({ setFileName, setLocation }) => {
        setFileName('c.mkv')
        setLocation(OLD_PATH)
      },
    ],
    [
      'the chain closed again',
      ({ setFileName, toggleLink }) => {
        toggleLink()
        setFileName('c.mkv')
        toggleLink()
      },
    ],
  ])('does not come back after %s', (_, takeBack) => {
    const fields = openedHistory()
    takeBack(fields)
    fields.isWidest.value = true
    fields.setReplacesLocations(true)
    fields.setReplacesLocations(false)
    expect(fields.draft.value.fileName).toBe('a.mkv')
    expect(fields.hasChanges.value).toBe(false)
  })

  it('leaves the path of this scrobble when it ended with another name', () => {
    const { isWidest, draft, changes, setFileName, toggleLink } = openedHistory({ location: 'F:\\Anime\\other.mkv' })
    isWidest.value = true
    toggleLink()
    setFileName('c.mkv')
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', renameInPath: true })
    isWidest.value = false
    expect(draft.value.isLinked).toBe(false)
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv' })
  })
})

describe('"replace all" in a row of Files', () => {
  it('needs a path', () => {
    const { draft, changes, locationError, setFileName, setLocation, setReplacesLocations } = opened(filesRow)
    setFileName('c.mkv')
    expect(locationError.value).toBeNull()
    setReplacesLocations(true)
    expect(draft.value).toMatchObject({ fileName: 'c.mkv', location: '' })
    expect(locationError.value).toMatch(/cannot be removed/)

    setLocation(NEW_PATH)
    expect(locationError.value).toBeNull()
    expect(changes.value).toEqual(replaced)
    setReplacesLocations(false)
    expect(locationError.value).toBeNull()
    expect(changes.value).toEqual({ ...nothing, fileName: 'c.mkv', renameInPath: true })
  })
})

describe('locationError', () => {
  it('is about a changed path only, and lets the one path be removed', () => {
    const { changes, locationError, setLocation } = openedHistory({ location: 'F:\\Anime\\' })
    expect(locationError.value).toBeNull()
    setLocation('F:\\Anime\\New\\')
    expect(locationError.value).toMatch(/full path/)
    setLocation('https://example.com/a')
    expect(locationError.value).toBeNull()
    setLocation('')
    expect(locationError.value).toBeNull()
    expect(changes.value.location).toBe('')
  })
})
