import type { PeriodStats, ScrobbleModel } from '@/types/scrobbles'
import { formatMeasure, playsText } from '@/lib/measure'
import { localDayKey } from '@/lib/time'

/** The sums of the whole day of a scrobble, or `null` when it has no date. */
export function daySummary(scrobble: ScrobbleModel, days: PeriodStats[]): string | null {
  const key = localDayKey(scrobble.playedAt)
  const day = days.find(({ period }) => period === key)
  return day === undefined
    ? null
    : `${formatMeasure(day.totalScrobbleDuration, 'time')} watched · ${playsText(day.count)}`
}
