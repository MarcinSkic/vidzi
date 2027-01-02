import type { SelectedRow } from './scrobbleSelection'
import type { ScrobbleTarget } from '@/types/query'
import type { TargetSummary } from '@/types/scrobbles'
import { computed, ref, shallowRef } from 'vue'
import { toast } from 'vue-sonner'
import { errorMessage } from '@/lib/errors'
import { getTargetSummary, logError } from '@/services/tauri'
import { chosenEntries, targetOf, widestTarget } from './scrobbleSelection'

interface Selection {
  row: SelectedRow
  /** Of the widest target. */
  summary: TargetSummary
}

/** Grows with every click, for both dialogs together: only the last one may open its dialog. */
let latestOpening = 0

/** What the dialogs for editing and for deleting scrobbles have in common. */
export function useScrobbleDialog() {
  const isOpen = ref(false)
  const isWorking = ref(false)
  const workError = ref<string | null>(null)
  /**
   * What was chosen, not the row of the table, which can change while the dialog is open. It stays
   * after closing, for the closing animation.
   */
  const selection = shallowRef<Selection | null>(null)
  const includesMatching = ref(false)

  /** How many more scrobbles the checkbox would add; 0 = there is nothing to ask about. */
  const otherMatchingCount = computed(() => selection.value?.row.kind === 'scrobble'
    ? Math.max(0, selection.value.summary.count - 1)
    : 0)
  const affectedCount = computed(() => {
    if (selection.value === null)
      return 0
    return selection.value.row.kind === 'file' || includesMatching.value
      ? selection.value.summary.count
      : 1
  })

  const ownEntries = computed(() => selection.value === null
    ? []
    : chosenEntries(selection.value.row, selection.value.summary, includesMatching.value))
  /** Whether the AniList entries of files change too; asked only when there are any. */
  const changesEntries = ref(true)

  /**
   * Opens only once the number of scrobbles is known, and only if nothing else was chosen in the
   * meantime. Resolves with whether it has opened.
   */
  async function open(row: SelectedRow): Promise<boolean> {
    const opening = ++latestOpening
    try {
      const summary = await getTargetSummary(widestTarget(row))
      if (opening !== latestOpening)
        return false
      selection.value = { row, summary }
    }
    catch (error) {
      if (opening !== latestOpening)
        return false
      logError('Counting the chosen scrobbles failed')
      toast.error(`Could not read the scrobbles: ${errorMessage(error)}`)
      return false
    }
    includesMatching.value = false
    changesEntries.value = true
    workError.value = null
    isOpen.value = true
    return true
  }

  /** Escape, a click outside, the cross and "Cancel". Not during the work: its error would be lost. */
  function onOpenChange(shouldBeOpen: boolean): void {
    if (!isWorking.value)
      isOpen.value = shouldBeOpen
  }

  /** Does the work on the chosen scrobbles and closes the dialog; an error stays in it. */
  async function run(work: (target: ScrobbleTarget) => Promise<void>): Promise<void> {
    if (selection.value === null || isWorking.value)
      return
    isWorking.value = true
    workError.value = null
    try {
      await work(targetOf(selection.value.row, includesMatching.value))
      isOpen.value = false
    }
    catch (error) {
      logError('Changing the chosen scrobbles failed')
      workError.value = errorMessage(error)
    }
    finally {
      isWorking.value = false
    }
  }

  return {
    isOpen,
    isWorking,
    workError,
    selection,
    includesMatching,
    otherMatchingCount,
    affectedCount,
    ownEntries,
    changesEntries,
    open,
    onOpenChange,
    run,
  }
}
