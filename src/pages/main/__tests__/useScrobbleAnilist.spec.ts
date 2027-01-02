import type { DiscordConfig } from '@/types/discord'
import type { ScrobbleModel } from '@/types/scrobbles'
import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { shallowRef } from 'vue'
import { useDiscordStore } from '@/stores/discord'
import { useScrobbleAnilist } from '../useScrobbleAnilist'

vi.mock('@/services/tauri', () => ({}))

const entry = { id: 1, title: 'Opening', coverUrl: null }
const config: DiscordConfig = {
  enabled: true,
  pauseMinutes: 2,
  folders: [
    {
      path: 'F:\\Anime',
      anilist: entry,
      nameRegex: '',
      line1: '{{ anilist or file }}',
      line2: '',
      thumbnailSource: null,
    },
  ],
  files: [],
  defaultNameRegex: '',
}

function scrobble(location: string | null): ScrobbleModel {
  return {
    id: '0a1b2c3d-0000-0000-0000-000000000001',
    fileName: 'OP.mkv',
    title: null,
    inRepeat: false,
    videoDuration: 90,
    scrobbleDuration: null,
    playedAt: null,
    createdAt: '2026-12-01T12:16:00.000Z',
    source: 'file',
    location,
    live: null,
    player: null,
  }
}

describe('useScrobbleAnilist', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('follows the settings, and does not take the entry of the folder for one of the file', () => {
    const discord = useDiscordStore()
    const { obstacle, discordFile } = useScrobbleAnilist(() => scrobble('F:\\Anime\\OP.mkv'))
    expect(obstacle.value).not.toBeNull()

    discord.config = config
    expect(obstacle.value).toBeNull()
    expect(discordFile.value).toBeNull()

    discord.config = {
      ...config,
      files: [
        { path: 'F:\\Anime\\OP.mkv', anilist: entry },
      ],
    }
    expect(discordFile.value?.anilist).toEqual(entry)
  })

  it('follows the scrobble', () => {
    useDiscordStore().config = config
    const current = shallowRef(scrobble('F:\\Anime\\OP.mkv'))
    const { obstacle, discordFile } = useScrobbleAnilist(() => current.value)
    expect(obstacle.value).toBeNull()

    current.value = scrobble(null)
    expect(obstacle.value).toBe('The path of this file was not saved')
    expect(discordFile.value).toBeNull()
  })
})
