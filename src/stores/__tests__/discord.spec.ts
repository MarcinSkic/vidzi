import type { AnilistEntry, DiscordConfig } from '@/types/discord'
import { createPinia, disposePinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  fetchAnilistEntry,
  getDiscordConfig,
  onDiscordChanged,
  previewEpisodes,
  removeDiscordFile,
  setDiscordEnabled,
  setDiscordFileAnilist,
  setDiscordFolderAnilist,
  setDiscordFolderText,
} from '@/services/tauri'
import { useDiscordStore } from '../discord'

vi.mock('@/services/tauri', () => ({
  addDiscordFolders: vi.fn(),
  fetchAnilistEntry: vi.fn(),
  getDiscordConfig: vi.fn(),
  logError: vi.fn(),
  onDiscordChanged: vi.fn(),
  previewEpisodes: vi.fn(),
  removeDiscordFile: vi.fn(),
  removeDiscordFolder: vi.fn(),
  setDiscordEnabled: vi.fn(),
  setDiscordFileAnilist: vi.fn(),
  setDiscordFolderAnilist: vi.fn(),
  setDiscordFolderText: vi.fn(),
}))

const on: DiscordConfig = {
  enabled: true,
  folders: [
    {
      path: 'F:\\Anime',
      shownText: 'fileName',
      anilist: null,
      episodeRegex: 'E(\\d+)',
    },
  ],
  files: [],
  defaultEpisodeRegex: 'E(\\d+)',
}
const off: DiscordConfig = { ...on, enabled: false }

describe('useDiscordStore', () => {
  let emit: (config: DiscordConfig) => void
  const unlisten = vi.fn()

  beforeEach(() => {
    vi.resetAllMocks()
    setActivePinia(createPinia())
    vi.mocked(onDiscordChanged).mockImplementation(async (handler) => {
      emit = handler
      return unlisten
    })
    vi.mocked(getDiscordConfig).mockResolvedValue(on)
  })

  it('loads the settings', async () => {
    const store = useDiscordStore()
    const started = store.start()
    expect(store.isLoading).toBe(true)
    await started
    expect(store.config).toEqual(on)
    expect(store.isLoading).toBe(false)
  })

  it('keeps an event that came before the answer', async () => {
    vi.mocked(getDiscordConfig).mockImplementation(async () => {
      emit(off)
      return on
    })
    const store = useDiscordStore()
    await store.start()
    expect(store.config).toEqual(off)
  })

  it('reports a failed load until an event brings the settings', async () => {
    vi.mocked(getDiscordConfig).mockRejectedValue('no answer')
    const store = useDiscordStore()
    await store.start()
    expect(store.config).toBeNull()
    expect(store.loadError).toBe('no answer')
    expect(store.isLoading).toBe(false)

    emit(on)
    expect(store.config).toEqual(on)
    expect(store.loadError).toBeNull()
  })

  it('changes only when the event comes', async () => {
    const store = useDiscordStore()
    await store.start()
    await store.setFolderText('F:\\Anime', 'title')
    expect(setDiscordFolderText).toHaveBeenCalledWith('F:\\Anime', 'title')
    expect(store.config).toEqual(on)
  })

  it('saves an AniList entry, which also changes only when the event comes', async () => {
    const entry: AnilistEntry = { id: 101633, title: 'BanG Dream! 2nd Season', coverUrl: null }
    const store = useDiscordStore()
    await store.start()
    await store.setFolderAnilist('F:\\Anime', entry, '')
    expect(setDiscordFolderAnilist).toHaveBeenCalledWith('F:\\Anime', entry, '')
    expect(store.config).toEqual(on)
  })

  it('saves and removes the entry of a file, which also changes only when the event comes', async () => {
    const entry: AnilistEntry = { id: 101633, title: 'BanG Dream! 2nd Season', coverUrl: null }
    const store = useDiscordStore()
    await store.start()
    await store.setFileAnilist('F:\\Anime\\OP.mkv', entry)
    expect(setDiscordFileAnilist).toHaveBeenCalledExactlyOnceWith('F:\\Anime\\OP.mkv', entry)
    await store.removeFile('F:\\Anime\\OP.mkv')
    expect(removeDiscordFile).toHaveBeenCalledExactlyOnceWith('F:\\Anime\\OP.mkv')
    expect(store.config).toEqual(on)
  })

  it('passes on the answers for the AniList form without keeping them', async () => {
    const entry: AnilistEntry = { id: 101633, title: 'BanG Dream! 2nd Season', coverUrl: null }
    const preview = {
      files: [
        { name: 'a - 02.mkv', episode: 2 },
      ],
    }
    vi.mocked(fetchAnilistEntry).mockResolvedValue(entry)
    vi.mocked(previewEpisodes).mockResolvedValue(preview)
    const store = useDiscordStore()
    await store.start()
    await expect(store.fetchEntry('101633')).resolves.toEqual(entry)
    await expect(store.previewFolder('F:\\Anime', '(1)')).resolves.toEqual(preview)
    expect(previewEpisodes).toHaveBeenCalledWith('F:\\Anime', '(1)')
    expect(store.config).toEqual(on)
  })

  it('stays off when switching off could not be saved', async () => {
    vi.mocked(setDiscordEnabled).mockImplementation(async () => {
      emit(off)
      throw new Error('database is locked')
    })
    const store = useDiscordStore()
    await store.start()
    await expect(store.setEnabled(false)).rejects.toThrow('database is locked')
    expect(store.config).toEqual(off)
  })

  it('stops listening when it is disposed', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    await useDiscordStore().start()
    disposePinia(pinia)
    expect(unlisten).toHaveBeenCalledOnce()
  })
})
