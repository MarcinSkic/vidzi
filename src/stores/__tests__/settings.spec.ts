import type { SettingsView } from '@/types/settings'
import { createPinia, disposePinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getSettings, onSettingsChanged, saveSetting } from '@/services/tauri'
import { useSettingsStore } from '../settings'

vi.mock('@/services/tauri', () => ({
  getSettings: vi.fn(),
  logError: vi.fn(),
  onSettingsChanged: vi.fn(),
  saveSetting: vi.fn(),
}))

const saved: SettingsView = {
  dbPath: null,
  percentageRequiredToScrobble: 0.7,
  liveMinutesRequiredToScrobble: 10,
  vlcPassword: 'password',
  saveDate: true,
  vlcPort: 9080,
  trackVlc: true,
  trackMpv: true,
  thumbnailSource: 'cover',
  logLevel: 'warn',
  activeDbPath: 'C:\\tracker.db',
  defaultDbPath: 'C:\\tracker.db',
  isRestartNeeded: false,
}
const changed: SettingsView = { ...saved, vlcPort: 8080 }

describe('useSettingsStore', () => {
  let emit: (settings: SettingsView) => void
  const unlisten = vi.fn()

  beforeEach(() => {
    vi.resetAllMocks()
    setActivePinia(createPinia())
    vi.mocked(onSettingsChanged).mockImplementation(async (handler) => {
      emit = handler
      return unlisten
    })
    vi.mocked(getSettings).mockResolvedValue(saved)
  })

  it('loads the settings once and follows the events', async () => {
    const store = useSettingsStore()
    await store.start()
    await store.start()
    expect(getSettings).toHaveBeenCalledOnce()
    expect(store.current).toEqual(saved)
    emit(changed)
    expect(store.current).toEqual(changed)
  })

  it('keeps an event newer than the first answer', async () => {
    vi.mocked(getSettings).mockImplementation(async () => {
      emit(changed)
      return saved
    })
    const store = useSettingsStore()
    await store.start()
    expect(store.current).toEqual(changed)
  })

  it('reports a failed load', async () => {
    vi.mocked(getSettings).mockRejectedValue('no answer')
    const store = useSettingsStore()
    await store.start()
    expect(store.current).toBeNull()
    expect(store.loadError).toBe('no answer')
  })

  it('sends one key, and only the event changes what is shown', async () => {
    const store = useSettingsStore()
    await store.start()
    await store.save('vlcPort', 8080)
    expect(saveSetting).toHaveBeenCalledExactlyOnceWith('vlcPort', 8080)
    expect(store.current).toEqual(saved)
  })

  it('passes on a failed save and changes nothing', async () => {
    vi.mocked(saveSetting).mockRejectedValue('locked')
    const store = useSettingsStore()
    await store.start()
    await expect(store.save('trackVlc', false)).rejects.toBe('locked')
    expect(store.current).toEqual(saved)
  })

  it('stops listening when it is disposed', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    await useSettingsStore().start()
    disposePinia(pinia)
    expect(unlisten).toHaveBeenCalledOnce()
  })
})
