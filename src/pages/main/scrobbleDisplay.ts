import type { ScrobbleModel } from '@/types/scrobbles'
import type { ShownOnDiscord, WatchedProgress } from '@/types/status'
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

/** So that a part of a few seconds is still visible in a long film. */
const MIN_SEGMENT_PX = 2

/** The CSS of a watched part on the bar. */
export function segmentStyle({ start, end }: WatchedProgress['ranges'][number]) {
  return {
    // Room for the minimal width at the very end of the bar.
    left: `min(${start * 100}%, 100% - ${MIN_SEGMENT_PX}px)`,
    width: `${(end - start) * 100}%`,
    minWidth: `${MIN_SEGMENT_PX}px`,
  }
}

/** The CSS `left` of a marker centred on a place of the bar, but never sticking out of it. */
export function markerLeft(place: number, halfWidthPx: number): string {
  return `clamp(${halfWidthPx}px, ${place * 100}%, 100% - ${halfWidthPx}px)`
}

/** The watched share of the file in whole percents. */
export function watchedPercent(ranges: WatchedProgress['ranges']): number {
  const share = ranges.reduce((sum, { start, end }) => sum + end - start, 0)
  return Math.round(share * 100)
}

/** A place in the file (a fraction of it) as a time. */
export function placeText(place: number, total: number | null): string {
  // `formatClock` rounds down, as the players do, but 0.7 * 90 is 62.99999999999999.
  return formatClock(total === null
    ? null
    : place * total + 1e-6)
}

/** What to do when playing on is not enough for the file to count; `null` when it is, or has counted. */
export function missingText({ scrobbleAt, missingSeconds }: WatchedProgress): string | null {
  if (scrobbleAt !== null || missingSeconds <= 0)
    return null
  // Rounded up, so it never says 0:00.
  return `${formatClock(Math.ceil(missingSeconds))} more needed, go back to an unwatched part`
}

export function progressText(watched: number | null, total: number | null): string {
  return `${formatClock(watched)} / ${formatClock(total)}`
}
