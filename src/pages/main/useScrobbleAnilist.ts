import type { ScrobbleModel } from '@/types/scrobbles'
import { computed } from 'vue'
import { useDiscordStore } from '@/stores/discord'
import { anilistObstacle, findDiscordFile } from './scrobbleAnilist'

/** What can be done with the AniList entry of a scrobble's file, for everything that offers it. */
export function useScrobbleAnilist(scrobble: () => ScrobbleModel) {
  const discord = useDiscordStore()

  /** Why an entry cannot be set, or `null`. */
  const obstacle = computed(() => anilistObstacle(scrobble(), discord.config))
  /** With the entry of the file itself. One of its folder does not count. */
  const discordFile = computed(() => {
    const { location } = scrobble()
    return location === null
      ? null
      : findDiscordFile(location, discord.config)
  })

  return { obstacle, discordFile }
}
