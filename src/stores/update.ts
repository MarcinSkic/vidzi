import type { UnlistenFn } from '@tauri-apps/api/event'
import type { UpdateStatus } from '@/types/update'
import { defineStore } from 'pinia'
import { onScopeDispose, ref } from 'vue'
import { errorMessage } from '@/lib/errors'
import { getUpdateStatus, installUpdate, logError, onUpdateChanged } from '@/services/tauri'

/** Whether there is a newer version: one `get_update_status`, then every `update-changed` event. */
export const useUpdateStore = defineStore('update', () => {
  const status = ref<UpdateStatus>({ kind: 'idle' })

  let unlisten: UnlistenFn | null = null
  let isStarted = false
  let isDisposed = false
  let hasReceivedEvent = false

  async function start(): Promise<void> {
    if (isStarted)
      return
    isStarted = true

    try {
      // Listen first, then ask, as in the status store.
      const stopListening = await onUpdateChanged((next) => {
        hasReceivedEvent = true
        status.value = next
      })
      if (isDisposed) {
        stopListening()
        return
      }
      unlisten = stopListening

      const current = await getUpdateStatus()
      if (!hasReceivedEvent)
        status.value = current
    }
    catch (error) {
      // Only the log: the tray menu offers the update as well.
      logError(`Loading the update status failed: ${errorMessage(error)}`)
    }
  }

  /** The outcome comes in `status`, or the app ends. */
  async function install(): Promise<void> {
    await installUpdate()
  }

  onScopeDispose(() => {
    isDisposed = true
    unlisten?.()
    unlisten = null
  })

  return { status, start, install }
})
