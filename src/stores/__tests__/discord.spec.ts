import type { AnilistEntry, DiscordConfig, FolderForm, FolderPreview } from '@/types/discord'
import { createPinia, disposePinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  fetchAnilistEntry,
  getDiscordConfig,
  onDiscordChanged,
  previewDiscordFolder,
  removeDiscordFile,
  setDiscordEnabled,
  setDiscordFileAnilist,
  setDiscordFolder,
} from '@/services/tauri'
import { useDiscordStore } from '../discord'

vi.mock('@/services/tauri', () => ({
  addDiscordFolder: vi.fn(),
  addDiscordFolders: vi.fn(),
  fetchAnilistEntry: vi.fn(),
  getDiscordConfig: vi.fn(),
  logError: vi.fn(),
  onDiscordChanged: vi.fn(),
  previewDiscordFolder: vi.fn(),
  removeDiscordFile: vi.fn(),
  removeDiscordFolder: vi.fn(),
  setDiscordEnabled: vi.fn(),
  setDiscordFileAnilist: vi.fn(),
  setDiscordFolder: vi.fn(),
  setDiscordPauseMinutes: vi.fn(),
}))

const on: DiscordConfig = {
  enabled: true,
  pauseMinutes: 2,
  folders: [
    {
      path: 'F:\\Anime',
      anilist: null,
      nameRegex: 'E(\\d+)',
      line1: '{{ anilist or file }}',
      line2: '',
      thumbnailSource: null,
    },
  ],
  files: [],
  defaultNameRegex: 'E(\\d+)',
}
const off: DiscordConfig = { ...on, enabled: false }

const entry: AnilistEntry = { id: 101633, title: 'BanG Dream! 2nd Season', coverUrl: null }
const form: FolderForm = {
  anilist: entry,
  nameRegex: '',
  line1: '{{ anilist }}',
  line2: '',
  thumbnailSource: 'file',
}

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

  it.each([entry, null])('saves a folder, which changes only when the event comes: %j', async (anilist) => {
    const store = useDiscordStore()
    await store.start()
    await store.setFolder('F:\\Anime', { ...form, anilist })
    expect(setDiscordFolder).toHaveBeenCalledExactlyOnceWith('F:\\Anime', { ...form, anilist })
    expect(store.config).toEqual(on)
  })

  it('saves and removes the entry of a file, which also changes only when the event comes', async () => {
    const store = useDiscordStore()
    await store.start()
    await store.setFileAnilist('F:\\Anime\\OP.mkv', entry)
    expect(setDiscordFileAnilist).toHaveBeenCalledExactlyOnceWith('F:\\Anime\\OP.mkv', entry)
    await store.removeFile('F:\\Anime\\OP.mkv')
    expect(removeDiscordFile).toHaveBeenCalledExactlyOnceWith('F:\\Anime\\OP.mkv')
    expect(store.config).toEqual(on)
  })

  it('passes on the answers for the forms without keeping them', async () => {
    const preview: FolderPreview = {
      nameRegexError: null,
      line1Error: null,
      line2Error: null,
      groups: [],
      files: [
        {
          name: 'a - 02.mkv',
          index: 2,
          line1: entry.title,
          line2: null,
        },
      ],
    }
    vi.mocked(fetchAnilistEntry).mockResolvedValue(entry)
    vi.mocked(previewDiscordFolder).mockResolvedValue(preview)
    const store = useDiscordStore()
    await store.start()
    await expect(store.fetchEntry('101633')).resolves.toEqual(entry)
    await expect(store.previewFolder('F:\\Anime', form)).resolves.toEqual(preview)
    expect(previewDiscordFolder).toHaveBeenCalledWith('F:\\Anime', form)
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
