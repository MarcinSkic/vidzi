import type { UnlistenFn } from '@tauri-apps/api/event'
import type { DiscordConfig } from '@/types/discord'
import { defineStore } from 'pinia'
import { onScopeDispose, ref, watch } from 'vue'
import { errorMessage } from '@/lib/errors'
import { logError, onWindowFocused, onWindowShown } from '@/services/tauri'
import { useDiscordStore } from './discord'
import { useSettingsStore } from './settings'

/** Missing pictures are asked for again at most this often. */
export const RETRY_INTERVAL_MS = 60_000

/**
 * What decides about the pictures besides the settings, as text: which entry each folder and file has,
 * its cover, and the choice of the folder. The folders count also without an entry, because the entry
 * of a file works only inside one of them.
 */
function picturesKey({ folders, files }: DiscordConfig): string {
  return JSON.stringify([
    folders.map(({ path, anilist, thumbnailSource }) => [
      path,
      anilist?.id,
      anilist?.coverUrl,
      thumbnailSource,
    ]),
    files.map(({ path, anilist }) => [path, anilist.id, anilist.coverUrl]),
  ])
}

/** When the pictures of scrobbles in the lists have to be loaded again. The pictures are in `RowThumbnail`. */
export const useThumbnailsStore = defineStore('thumbnails', () => {
  const discord = useDiscordStore()
  const settings = useSettingsStore()

  /** A part of every address; a new one loads all pictures again. */
  const version = ref(0)
  /** With a new one only the missing pictures are asked for again. */
  const attempt = ref(0)

  let lastRetryAt = Date.now()
  let unlisteners: UnlistenFn[] = []
  let isStarted = false
  let isDisposed = false

  function reloadAll(): void {
    version.value++
  }

  // Apart, because the two come from Rust separately.
  for (const deciding of [
    () => discord.config && picturesKey(discord.config),
    () => settings.current && settings.current.thumbnailSource,
  ]) {
    watch(deciding, (_, previous) => {
      // The first one is what Rust has used from the beginning.
      if (previous !== null)
        reloadAll()
    })
  }

  /** When the user comes back to the window: meanwhile a drive could have been connected. */
  function retryMissing(): void {
    if (Date.now() - lastRetryAt < RETRY_INTERVAL_MS)
      return
    lastRetryAt = Date.now()
    attempt.value++
  }

  async function start(): Promise<void> {
    if (isStarted)
      return
    isStarted = true
    try {
      const listeners = await Promise.all([
        onWindowShown(retryMissing),
        onWindowFocused(retryMissing),
      ])
      if (isDisposed)
        listeners.forEach(stopListening => stopListening())
      else
        unlisteners = listeners
    }
    catch (error) {
      logError(`Subscribing to the window for thumbnails failed: ${errorMessage(error)}`)
    }
  }

  onScopeDispose(() => {
    isDisposed = true
    unlisteners.forEach(stopListening => stopListening())
    unlisteners = []
  })

  return {
    version,
    attempt,
    start,
    reloadAll,
  }
})
