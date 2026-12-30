import type { DiscordConfig } from '@/types/discord'
import { createPinia, disposePinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getDiscordConfig, onDiscordChanged, setDiscordEnabled, setDiscordFolderText } from '@/services/tauri'
import { useDiscordStore } from '../discord'

vi.mock('@/services/tauri', () => ({
  addDiscordFolders: vi.fn(),
  getDiscordConfig: vi.fn(),
  logError: vi.fn(),
  onDiscordChanged: vi.fn(),
  removeDiscordFolder: vi.fn(),
  setDiscordEnabled: vi.fn(),
  setDiscordFolderText: vi.fn(),
}))

const on: DiscordConfig = {
  enabled: true,
  folders: [
    { path: 'F:\\Anime', shownText: 'fileName' },
  ],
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
