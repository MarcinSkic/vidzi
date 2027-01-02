import type { ScrobbleModel } from '@/types/scrobbles'
import type { ShownOnDiscord } from '@/types/status'
import { formatClock } from '@/lib/time'

/** The lines about the current scrobble: the same as on Discord, if it is shown there. */
export function scrobbleLines(scrobble: ScrobbleModel, discord: ShownOnDiscord | null) {
  const title = discord?.title ?? scrobble.title ?? scrobble.fileName
  return {
    title,
    detail: discord?.detail ?? null,
    /** The title can come from AniList, so this says which file it is. */
    tooltip: scrobble.location ?? title,
  }
}

/** Whose picture to show next to a scrobble in History; `null` when Rust would have none for it. */
export function thumbnailIdOf(scrobble: ScrobbleModel): string | null {
  return scrobble.source === 'file' && scrobble.location !== null
    ? scrobble.id
    : null
}

/** 0–100, or `null` while the length is unknown. */
export function progressPercent(watched: number | null, total: number | null): number | null {
  if (watched === null || total === null || total <= 0)
    return null
  return Math.min(100, (watched / total) * 100)
}

export function progressText(watched: number | null, total: number | null): string {
  return `${formatClock(watched)} / ${formatClock(total)}`
}
