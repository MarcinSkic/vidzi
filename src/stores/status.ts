import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Status } from '@/types/status'
import { defineStore } from 'pinia'
import { onScopeDispose, ref } from 'vue'
import { errorMessage } from '@/lib/errors'
import { getStatus, logError, onStatusChanged } from '@/services/tauri'

/** The live scrobbler status: one `get_status`, then every `status-changed` event. */
export const useStatusStore = defineStore('status', () => {
  const status = ref<Status | null>(null)
  const isLoading = ref(false)
  const loadError = ref<string | null>(null)

  let unlisten: UnlistenFn | null = null
  let isStarted = false
  let isDisposed = false
  let hasReceivedEvent = false

  async function start(): Promise<void> {
    if (isStarted)
      return
    isStarted = true
    isLoading.value = true

    try {
      // Listen first, then ask: a change between the two calls is not lost (plan F3 pt 15).
      const stopListening = await onStatusChanged((next) => {
        hasReceivedEvent = true
        status.value = next
        loadError.value = null
      })
      if (isDisposed) {
        stopListening()
        return
      }
      unlisten = stopListening

      const current = await getStatus()
      // An event that already arrived is at least as fresh as this snapshot.
      if (!hasReceivedEvent)
        status.value = current
      loadError.value = null
    }
    catch (error) {
      loadError.value = errorMessage(error)
      logError(`Loading the status failed: ${loadError.value}`)
    }
    finally {
      isLoading.value = false
    }
  }

  onScopeDispose(() => {
    isDisposed = true
    unlisten?.()
    unlisten = null
  })

  return { status, isLoading, loadError, start }
})
