import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Settings, SettingsView } from '@/types/settings'
import { defineStore } from 'pinia'
import { onScopeDispose, ref } from 'vue'
import { errorMessage } from '@/lib/errors'
import { getSettings, logError, onSettingsChanged, saveSetting } from '@/services/tauri'

/**
 * `settings.json`: one `get_settings`, then every `settings-changed` event. `save` never touches
 * `current`; the event brings the result, and after a failed save there is none.
 */
export const useSettingsStore = defineStore('settings', () => {
  const current = ref<SettingsView | null>(null)
  const loadError = ref<string | null>(null)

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
      const stopListening = await onSettingsChanged((next) => {
        hasReceivedEvent = true
        current.value = next
        loadError.value = null
      })
      if (isDisposed) {
        stopListening()
        return
      }
      unlisten = stopListening

      const loaded = await getSettings()
      if (!hasReceivedEvent)
        current.value = loaded
    }
    catch (error) {
      loadError.value = errorMessage(error)
      logError(`Loading the settings failed: ${loadError.value}`)
    }
  }

  async function save<K extends keyof Settings>(key: K, value: Settings[K]): Promise<void> {
    await saveSetting(key, value)
  }

  onScopeDispose(() => {
    isDisposed = true
    unlisten?.()
    unlisten = null
  })

  return {
    current,
    loadError,
    start,
    save,
  }
})
