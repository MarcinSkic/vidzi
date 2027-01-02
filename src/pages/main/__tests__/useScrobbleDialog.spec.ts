import type { SelectedRow } from '../scrobbleSelection'
import type { ScrobbleModel, TargetSummary } from '@/types/scrobbles'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { toast } from 'vue-sonner'
import { getTargetSummary } from '@/services/tauri'
import { useScrobbleDialog } from '../useScrobbleDialog'

vi.mock('@/services/tauri', () => ({
  getTargetSummary: vi.fn(),
  logError: vi.fn(),
}))
vi.mock('vue-sonner', () => ({
  toast: {
    error: vi.fn(),
  },
}))

const scrobble: ScrobbleModel = {
  id: '0a1b2c3d-0000-0000-0000-000000000001',
  fileName: 'a.mkv',
  title: null,
  inRepeat: false,
  videoDuration: 90,
  scrobbleDuration: null,
  playedAt: null,
  createdAt: '2026-12-01T12:16:00.000Z',
  source: null,
  location: null,
  live: null,
  player: null,
}
const historyRow: SelectedRow = { kind: 'scrobble', scrobble }
const filesRow: SelectedRow = { kind: 'file', fileName: 'b.mkv', filters: {} }
const summary: TargetSummary = {
  count: 3,
  title: null,
  hasSeveralTitles: false,
  location: null,
  hasSeveralLocations: false,
  canRenameInPath: false,
  ownEntries: [],
}

describe('useScrobbleDialog', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.mocked(getTargetSummary).mockResolvedValue(summary)
  })

  it('counts one scrobble of History until the checkbox adds the rest', async () => {
    const dialog = useScrobbleDialog()
    expect(await dialog.open(historyRow)).toBe(true)
    expect(dialog.otherMatchingCount.value).toBe(2)
    expect(dialog.affectedCount.value).toBe(1)

    dialog.includesMatching.value = true
    expect(dialog.affectedCount.value).toBe(3)

    // The next scrobble starts with the checkbox off again.
    await dialog.open(historyRow)
    expect(dialog.affectedCount.value).toBe(1)
  })

  it('counts all plays of a file', async () => {
    const dialog = useScrobbleDialog()
    await dialog.open({ kind: 'file', fileName: 'a.mkv', filters: {} })
    expect(dialog.otherMatchingCount.value).toBe(0)
    expect(dialog.affectedCount.value).toBe(3)
  })

  it('does not open when the scrobbles cannot be counted', async () => {
    vi.mocked(getTargetSummary).mockRejectedValue('database error: locked')
    const dialog = useScrobbleDialog()
    expect(await dialog.open(historyRow)).toBe(false)
    expect(dialog.isOpen.value).toBe(false)
    expect(toast.error).toHaveBeenCalledOnce()
  })

  /** The first answer waits until the returned function gives it. */
  function delayFirstAnswer() {
    let answer: (given: TargetSummary | Promise<TargetSummary>) => void = () => {}
    vi.mocked(getTargetSummary).mockReturnValueOnce(new Promise((resolve) => {
      answer = resolve
    }))
    return (given: TargetSummary | Promise<TargetSummary>) => answer(given)
  }

  it('shows only the row clicked last', async () => {
    const answerFirst = delayFirstAnswer()
    const dialog = useScrobbleDialog()
    const first = dialog.open(historyRow)
    expect(await dialog.open(filesRow)).toBe(true)
    dialog.changesEntries.value = false

    answerFirst({ ...summary, count: 9 })
    expect(await first).toBe(false)
    expect(dialog.selection.value).toEqual({ row: filesRow, summary })
    expect(dialog.changesEntries.value).toBe(false)
  })

  it('opens only one of "Edit" and "Delete" clicked one after the other', async () => {
    const answerFirst = delayFirstAnswer()
    const editing = useScrobbleDialog()
    const deleting = useScrobbleDialog()
    const first = editing.open(historyRow)
    expect(await deleting.open(historyRow)).toBe(true)

    answerFirst(Promise.reject(new Error('locked')))
    expect(await first).toBe(false)
    expect(editing.isOpen.value).toBe(false)
    expect(deleting.isOpen.value).toBe(true)
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('closes after the work, but stays open with its error', async () => {
    const dialog = useScrobbleDialog()
    await dialog.open(historyRow)
    await dialog.run(() => Promise.reject(new Error('locked')))
    expect(dialog.isOpen.value).toBe(true)
    expect(dialog.workError.value).toBe('locked')

    const work = vi.fn(async () => {
      dialog.onOpenChange(false)
      expect(dialog.isOpen.value).toBe(true)
    })
    await dialog.run(work)
    expect(work).toHaveBeenCalledWith({ kind: 'one', id: scrobble.id })
    expect(dialog.workError.value).toBeNull()
    expect(dialog.isOpen.value).toBe(false)
  })
})
