import type { Settings } from '@/types/settings'
import { toast } from 'vue-sonner'
import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'
import { useSettingsStore } from '@/stores/settings'

/** For the message after a failed save. */
const SETTING_NAMES: Record<keyof Settings, string> = {
  dbPath: 'database file',
  percentageRequiredToScrobble: 'share of a file',
  liveMinutesRequiredToScrobble: 'minutes of a live broadcast',
  vlcPassword: 'VLC password',
  saveDate: 'choice about dates',
  vlcPort: 'VLC port',
  trackVlc: 'VLC switch',
  trackMpv: 'mpv switch',
  thumbnailSource: 'choice of pictures',
  logLevel: 'log level',
}

/** Saves one setting and reports a failure. Resolves with what went wrong, `null` after a success. */
export function useSaveSetting() {
  const settings = useSettingsStore()

  return async function save<K extends keyof Settings>(key: K, value: Settings[K]): Promise<string | null> {
    try {
      await settings.save(key, value)
      return null
    }
    catch (error) {
      // Without the message, which can quote the user's path: that must not get into the log.
      logError(`Saving the setting ${key} failed`)
      const message = errorMessage(error)
      toast.error(`Could not save the ${SETTING_NAMES[key]}: ${message}`)
      return message
    }
  }
}
