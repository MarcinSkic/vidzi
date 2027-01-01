import type { DiscordFile, FolderForm, FolderPreview } from '@/types/discord'
import { useTimeoutFn } from '@vueuse/core'
import { computed, onScopeDispose, shallowRef, watch } from 'vue'
import { errorMessage } from '@/lib/errors'
import { TYPING_PAUSE_MS } from './useFiltersForm'

/**
 * What the form of a folder would show for its files: at once when it opens, then after a pause in
 * changes. `path`, `form` and `ownFiles` have to read reactive state, because their changes are watched.
 * `ownFiles` are the files with their own entry: Rust knows them, but they change the answer.
 */
export function useFolderPreview(
  path: () => string,
  form: () => FolderForm,
  ownFiles: () => DiscordFile[],
  load: (path: string, form: FolderForm) => Promise<FolderPreview>,
) {
  /** The newest answer with the form it is about, which can be older than what is in the fields now. */
  const answer = shallowRef<{ form: FolderForm, preview: FolderPreview } | null>(null)
  /** The folder could not be read. Says nothing about the fields, so it must not stop the save. */
  const loadError = shallowRef<string | null>(null)
  /** Also during the pause in typing: what is shown belongs to an older form. */
  const isPreviewing = shallowRef(false)

  /** Only the answer to the newest request counts, and none after a change or after closing. */
  let latestRequest = 0

  // Stops by itself when the component is unmounted.
  const typingPause = useTimeoutFn(loadPreview, TYPING_PAUSE_MS, { immediate: false })

  async function loadPreview(): Promise<void> {
    const request = ++latestRequest
    const requestedForm = form()
    isPreviewing.value = true
    try {
      const preview = await load(path(), requestedForm)
      if (request !== latestRequest)
        return
      answer.value = { form: requestedForm, preview }
      loadError.value = null
    }
    catch (error) {
      if (request !== latestRequest)
        return
      answer.value = null
      loadError.value = errorMessage(error)
    }
    isPreviewing.value = false
  }

  // As text, to compare the content: every `discord-changed` event brings new objects, also when only
  // the switch has changed.
  watch(() => JSON.stringify([
    path(),
    form(),
    ownFiles(),
  ]), () => {
    latestRequest++
    loadError.value = null
    isPreviewing.value = true
    typingPause.start()
  })

  /** The error of a field disappears once the field is edited: it was about the previous text. */
  function errorOf(field: 'nameRegex' | 'line1' | 'line2') {
    return computed(() => {
      if (answer.value === null || answer.value.form[field] !== form()[field])
        return null
      return answer.value.preview[`${field}Error`]
    })
  }

  const groups = computed(() => answer.value?.preview.groups ?? [])

  /**
   * The files with the lines that gave them, which can be older than the ones in the fields. `null` =
   * not known: nothing has been read yet, or a field was not valid.
   */
  const previewed = computed(() => {
    if (answer.value === null)
      return null
    const { form: { line1, line2 }, preview } = answer.value
    return preview.nameRegexError === null && preview.line1Error === null && preview.line2Error === null
      ? { files: preview.files, line1, line2 }
      : null
  })

  onScopeDispose(() => {
    latestRequest++
  })

  void loadPreview()

  return {
    previewed,
    groups,
    nameRegexError: errorOf('nameRegex'),
    line1Error: errorOf('line1'),
    line2Error: errorOf('line2'),
    loadError,
    isPreviewing,
  }
}
