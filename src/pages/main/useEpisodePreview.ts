import type { EpisodePreview } from '@/types/discord'
import { useTimeoutFn } from '@vueuse/core'
import { onScopeDispose, shallowRef } from 'vue'
import { errorMessage } from '@/lib/errors'
import { TYPING_PAUSE_MS } from './useFiltersForm'

/** The episode pattern being edited, and what it finds in the folder. */
export function useEpisodePreview(initialRegex: string, load: (regex: string) => Promise<EpisodePreview>) {
  const episodeRegex = shallowRef(initialRegex)
  const preview = shallowRef<EpisodePreview | null>(null)
  const previewError = shallowRef<string | null>(null)
  /** Also during the pause in typing: what is shown belongs to an older pattern. */
  const isPreviewing = shallowRef(false)

  /** Only the answer to the newest request counts, and none after a change or after closing. */
  let latestRequest = 0

  // Stops by itself when the component is unmounted.
  const typingPause = useTimeoutFn(loadPreview, TYPING_PAUSE_MS, { immediate: false })

  async function loadPreview(): Promise<void> {
    typingPause.stop()
    const request = ++latestRequest
    // Finds nothing on purpose, so there is nothing to look for.
    if (episodeRegex.value === '') {
      preview.value = null
      previewError.value = null
      isPreviewing.value = false
      return
    }
    isPreviewing.value = true
    try {
      const found = await load(episodeRegex.value)
      if (request !== latestRequest)
        return
      preview.value = found
      previewError.value = null
    }
    catch (error) {
      if (request !== latestRequest)
        return
      preview.value = null
      previewError.value = errorMessage(error)
    }
    isPreviewing.value = false
  }

  function typeRegex(regex: string): void {
    episodeRegex.value = regex
    // It was about the previous pattern.
    previewError.value = null
    latestRequest++
    isPreviewing.value = true
    typingPause.start()
  }

  function setRegex(regex: string): void {
    episodeRegex.value = regex
    previewError.value = null
    void loadPreview()
  }

  onScopeDispose(() => {
    latestRequest++
  })

  return {
    episodeRegex,
    preview,
    previewError,
    isPreviewing,
    loadPreview,
    typeRegex,
    setRegex,
  }
}
