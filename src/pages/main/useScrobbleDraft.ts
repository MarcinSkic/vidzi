import type { ScrobbleDraft, SelectedRow } from './scrobbleSelection'
import type { DiscordConfig } from '@/types/discord'
import type { OwnEntry, TargetSummary } from '@/types/scrobbles'
import { computed, ref, watch } from 'vue'
import { canBeLocation } from '@/lib/paths'
import { entryEffects, entryEffectsLabel } from './entryEffects'
import { canBeFileName, hasOtherNameInPath, isFilePath, withFileName, withHonestLink, withLocation, withToggledLink } from './pathLink'
import { changesOf, initialDraft } from './scrobbleSelection'

const EMPTY_DRAFT: ScrobbleDraft = {
  fileName: '',
  ownName: '',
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
  /** The path without what the user typed or chose in its field: the initial one, or renamed by the chain. */
  const untypedLocation = ref('')

  const hasSeveralTitles = computed(() => choice().isWidest && (choice().summary?.hasSeveralTitles ?? false))
  const hasSeveralLocations = computed(() => choice().isWidest && (choice().summary?.hasSeveralLocations ?? false))
  /** There is no one path to edit: they differ, and the user has not asked to replace them. */
  const keepsLocations = computed(() => hasSeveralLocations.value && !draft.value.shouldReplaceLocations)

  const hasTypedLocation = computed(() => {
    const location = draft.value.location.trim()
    return location !== untypedLocation.value.trim() && location !== initial.value.location.trim()
  })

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

  // Only about a path that would be saved: an old one is not a mistake of the user.
  const locationError = computed(() => {
    const { location } = changes.value
    if (location === null || canBeLocation(location))
      return null
    if (location !== '')
      return 'Enter the full path of a file, e.g. F:\\Anime\\a.mkv, or an address, e.g. https://example.com/a.mkv.'
    // One common path can be removed.
    return hasSeveralLocations.value
      ? 'Enter a path for all of them. Different paths cannot be removed together.'
      : null
  })

  const effects = computed(() => entryEffects(choice().ownEntries, { ...changes.value, updateAnilist: true }, choice().config))
  const entriesLabel = computed(() => locationError.value === null
    ? entryEffectsLabel(effects.value)
    : null)

  // "Also change…" shows the field of the path in another way. At once (`sync`), so that nothing can
  // see or save the state in between.
  watch(hasSeveralLocations, (isSeveral) => {
    draft.value = isSeveral
      // A path that is already typed would otherwise be left out without a word.
      ? { ...draft.value, shouldReplaceLocations: hasTypedLocation.value }
      : withHonestLink(draft.value)
  }, { flush: 'sync' })

  function start(row: SelectedRow, summary: TargetSummary): void {
    initial.value = initialDraft(row, summary)
    draft.value = { ...initial.value }
    untypedLocation.value = initial.value.location
  }

  function setFileName(fileName: string): void {
    const isTyped = hasTypedLocation.value
    // A path that is not shown and has another name stays, as such paths do in Rust.
    const isPathLeftOut = keepsLocations.value && hasOtherNameInPath(draft.value)
    draft.value = isPathLeftOut
      ? { ...draft.value, fileName, ownName: fileName }
      : withFileName(draft.value, fileName)
    if (!isTyped)
      untypedLocation.value = draft.value.location
  }

  function setLocation(location: string): void {
    draft.value = withLocation(draft.value, location)
  }

  function setReplacesLocations(shouldReplaceLocations: boolean): void {
    if (shouldReplaceLocations) {
      draft.value = withHonestLink({ ...draft.value, shouldReplaceLocations })
      return
    }
    // What was typed in the path goes away, together with the name that came from it.
    const isTyped = hasTypedLocation.value
    draft.value = {
      ...draft.value,
      shouldReplaceLocations,
      ...(isTyped && { location: untypedLocation.value, fileName: draft.value.ownName }),
    }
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
    locationError,
    effects,
    entriesLabel,
    start,
    setFileName,
    setLocation,
    setReplacesLocations,
    toggleLink,
  }
}
