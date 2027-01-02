import type { AnilistEntry, DiscordConfig } from '@/types/discord'
import type { SettingsView } from '@/types/settings'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { onWindowFocused, onWindowShown } from '@/services/tauri'
import { useDiscordStore } from '../discord'
import { useSettingsStore } from '../settings'
import { RETRY_INTERVAL_MS, useThumbnailsStore } from '../thumbnails'

vi.mock('@/services/tauri', () => ({
  logError: vi.fn(),
  onWindowFocused: vi.fn(),
  onWindowShown: vi.fn(),
}))

const entry: AnilistEntry = { id: 1, title: 'Show', coverUrl: 'https://example.com/a.jpg' }
const folder = {
  path: 'F:\\Anime',
  anilist: entry,
  nameRegex: '',
  line1: '{{ file }}',
  line2: '',
  thumbnailSource: null,
}
const config: DiscordConfig = {
  enabled: true,
  pauseMinutes: 2,
  folders: [folder],
  files: [],
  defaultNameRegex: '',
}

const settings: SettingsView = {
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

describe('useThumbnailsStore', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    setActivePinia(createPinia())
    vi.mocked(onWindowFocused).mockReset().mockResolvedValue(() => {})
    vi.mocked(onWindowShown).mockReset().mockResolvedValue(() => {})
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  async function versionAfter(next: DiscordConfig): Promise<number> {
    const discord = useDiscordStore()
    const thumbnails = useThumbnailsStore()
    discord.config = config
    await nextTick()
    expect(thumbnails.version).toBe(0)
    discord.config = next
    await nextTick()
    return thumbnails.version
  }

  it.each<[string, DiscordConfig]>([
    [
      'another entry of a folder',
      {
        ...config,
        folders: [
          {
            ...folder,
            anilist: { ...entry, id: 2 },
          },
        ],
      },
    ],
    [
      'no entry any more',
      {
        ...config,
        folders: [
          { ...folder, anilist: null },
        ],
      },
    ],
    [
      'another cover of the same entry',
      {
        ...config,
        folders: [
          {
            ...folder,
            anilist: { ...entry, coverUrl: null },
          },
        ],
      },
    ],
    [
      'another choice of pictures in a folder',
      {
        ...config,
        folders: [
          { ...folder, thumbnailSource: 'file' },
        ],
      },
    ],
    [
      'a folder removed',
      { ...config, folders: [] },
    ],
    [
      'an entry of a file',
      {
        ...config,
        files: [
          { path: 'F:\\Anime\\a.mkv', anilist: entry },
        ],
      },
    ],
  ])('loads the pictures again after a change of entries: %s', async (_, next) => {
    expect(await versionAfter(next)).toBe(1)
  })

  it.each<[string, DiscordConfig]>([
    [
      'nothing',
      structuredClone(config),
    ],
    [
      'the switch and the time after a pause',
      { ...config, enabled: false, pauseMinutes: 5 },
    ],
    [
      'the lines of a folder',
      {
        ...config,
        folders: [
          {
            ...folder,
            nameRegex: 'E',
            line1: 'a',
            line2: 'b',
          },
        ],
      },
    ],
  ])('does not load them again after another change: %s', async (_, next) => {
    expect(await versionAfter(next)).toBe(0)
  })

  it.each<[string, Partial<SettingsView>, number]>([
    [
      'the choice of pictures',
      { thumbnailSource: 'file' },
      1,
    ],
    [
      'the port of VLC',
      { vlcPort: 8080 },
      0,
    ],
  ])('after a change in the settings: %s', async (_, change, expected) => {
    const store = useSettingsStore()
    const thumbnails = useThumbnailsStore()
    store.current = settings
    await nextTick()
    expect(thumbnails.version).toBe(0)
    store.current = {
      ...settings,
      ...change,
    }
    await nextTick()
    expect(thumbnails.version).toBe(expected)
  })

  it('tries the missing ones again when the user comes back, but not too often', async () => {
    const thumbnails = useThumbnailsStore()
    await thumbnails.start()
    const comeBack = vi.mocked(onWindowFocused).mock.calls[0]![0]
    comeBack()
    expect(thumbnails.attempt).toBe(0)

    vi.advanceTimersByTime(RETRY_INTERVAL_MS)
    comeBack()
    vi.mocked(onWindowShown).mock.calls[0]![0]()
    expect(thumbnails.attempt).toBe(1)
    expect(thumbnails.version).toBe(0)
  })
})
