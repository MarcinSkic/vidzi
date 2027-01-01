import type { UnlistenFn } from '@tauri-apps/api/event'
import type { AnilistEntry, DiscordConfig, FolderForm, FolderPreview } from '@/types/discord'
import { defineStore } from 'pinia'
import { onScopeDispose, ref } from 'vue'
import { errorMessage } from '@/lib/errors'
import {
  addDiscordFolder,
  addDiscordFolders,
  fetchAnilistEntry,
  getDiscordConfig,
  logError,
  onDiscordChanged,
  previewDiscordFolder,
  removeDiscordFile,
  removeDiscordFolder,
  setDiscordEnabled,
  setDiscordFileAnilist,
  setDiscordFolder,
  setDiscordPauseMinutes,
} from '@/services/tauri'

/**
 * What may be shown on Discord: one `get_discord_config`, then every `discord-changed` event.
 *
 * The actions never touch `config`. The event brings the result, also of a failed action: after a
 * failed save of "off" Discord is off all the same.
 */
export const useDiscordStore = defineStore('discord', () => {
  const config = ref<DiscordConfig | null>(null)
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
      // Listen first, then ask, as in the status store.
      const stopListening = await onDiscordChanged((next) => {
        hasReceivedEvent = true
        config.value = next
        loadError.value = null
      })
      if (isDisposed) {
        stopListening()
        return
      }
      unlisten = stopListening

      const current = await getDiscordConfig()
      if (!hasReceivedEvent)
        config.value = current
    }
    catch (error) {
      loadError.value = errorMessage(error)
      logError(`Loading the Discord settings failed: ${loadError.value}`)
    }
    finally {
      isLoading.value = false
    }
  }

  async function setEnabled(enabled: boolean): Promise<void> {
    await setDiscordEnabled(enabled)
  }

  async function setPauseMinutes(minutes: number): Promise<void> {
    await setDiscordPauseMinutes(minutes)
  }

  async function addFolder(path: string, form: FolderForm): Promise<void> {
    await addDiscordFolder(path, form)
  }

  async function addFolders(paths: string[]): Promise<void> {
    await addDiscordFolders(paths)
  }

  async function setFolder(path: string, form: FolderForm): Promise<void> {
    await setDiscordFolder(path, form)
  }

  async function setFileAnilist(path: string, entry: AnilistEntry): Promise<void> {
    await setDiscordFileAnilist(path, entry)
  }

  // The next two only read, for the forms of a folder and a file, which keep the answers until they are saved.

  async function fetchEntry(link: string): Promise<AnilistEntry> {
    return fetchAnilistEntry(link)
  }

  async function previewFolder(path: string, form: FolderForm): Promise<FolderPreview> {
    return previewDiscordFolder(path, form)
  }

  async function removeFolder(path: string): Promise<void> {
    await removeDiscordFolder(path)
  }

  async function removeFile(path: string): Promise<void> {
    await removeDiscordFile(path)
  }

  onScopeDispose(() => {
    isDisposed = true
    unlisten?.()
    unlisten = null
  })

  return {
    config,
    isLoading,
    loadError,
    start,
    setEnabled,
    setPauseMinutes,
    addFolder,
    addFolders,
    setFolder,
    setFileAnilist,
    fetchEntry,
    previewFolder,
    removeFolder,
    removeFile,
  }
})
