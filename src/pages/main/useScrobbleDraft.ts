import type { ScrobbleDraft, SelectedRow } from './scrobbleSelection'
import type { DiscordConfig } from '@/types/discord'
import type { OwnEntry, TargetSummary } from '@/types/scrobbles'
import { computed, ref } from 'vue'
import { entryEffects, entryEffectsLabel } from './entryEffects'
import { canBeFileName, isFilePath, withFileName, withLocation, withToggledLink } from './pathLink'
import { changesOf, initialDraft } from './scrobbleSelection'

const EMPTY_DRAFT: ScrobbleDraft = {
  fileName: '',
  title: '',
  location: '',
  isLinked: false,
  shouldReplaceTitles: false,
  shouldReplaceLocations: false,
}

/** What the dialog for editing knows about its choice; it can change while the dialog is open. */
interface Choice {
  summary: TargetSummary | null
  /** All the scrobbles of the summary, not only the one from the row of History. */
  isWidest: boolean
  ownEntries: OwnEntry[]
  config: DiscordConfig | null
}

/** The fields of the dialog for editing, and what saving them would change. */
export function useScrobbleDraft(choice: () => Choice) {
  const initial = ref(EMPTY_DRAFT)
  const draft = ref(EMPTY_DRAFT)

  const hasSeveralTitles = computed(() => choice().isWidest && (choice().summary?.hasSeveralTitles ?? false))
  const hasSeveralLocations = computed(() => choice().isWidest && (choice().summary?.hasSeveralLocations ?? false))
  /** There is no one path to edit: they differ, and the user has not asked to replace them. */
  const keepsLocations = computed(() => hasSeveralLocations.value && !draft.value.shouldReplaceLocations)

  /** Nothing to link in a stream, on a disc and without a path. */
  const hasLink = computed(() => keepsLocations.value
    ? choice().summary?.canRenameInPath ?? false
    : isFilePath(draft.value.location))

  const changes = computed(() => changesOf(draft.value, initial.value, {
    hasSeveralTitles: hasSeveralTitles.value,
    hasSeveralLocations: hasSeveralLocations.value,
  }))
  const hasChanges = computed(() => changes.value.fileName !== null
    || changes.value.title !== null
    || changes.value.location !== null)

  const fileNameError = computed(() => {
    const name = draft.value.fileName.trim()
    if (name === '')
      return 'The file name cannot be empty.'
    // An old name that is not changing is not a mistake of the user.
    return hasLink.value && draft.value.isLinked && changes.value.fileName !== null && !canBeFileName(name)
      ? 'A file on Windows cannot have this name.'
      : null
  })

  const effects = computed(() => entryEffects(choice().ownEntries, { ...changes.value, updateAnilist: true }, choice().config))
  const entriesLabel = computed(() => entryEffectsLabel(effects.value))

  function start(row: SelectedRow, summary: TargetSummary): void {
    initial.value = initialDraft(row, summary)
    draft.value = { ...initial.value }
  }

  function setFileName(fileName: string): void {
    draft.value = withFileName(draft.value, fileName)
  }

  function setLocation(location: string): void {
    draft.value = withLocation(draft.value, location)
  }

  function toggleLink(): void {
    // Different paths have no one name to take over.
    draft.value = keepsLocations.value
      ? { ...draft.value, isLinked: !draft.value.isLinked }
      : withToggledLink(draft.value)
  }

  return {
    draft,
    hasSeveralTitles,
    hasSeveralLocations,
    keepsLocations,
    hasLink,
    changes,
    hasChanges,
    fileNameError,
    effects,
    entriesLabel,
    start,
    setFileName,
    setLocation,
    toggleLink,
  }
}
