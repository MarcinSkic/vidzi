import { z } from 'zod'
import { formatDuration } from './time'

/** What the bars show: the number of plays or the watched time. */
export const measureSchema = z.enum(['plays', 'time'])
export type Measure = z.infer<typeof measureSchema>

/** The field with the measure, in a row of Files as well as in a period; also the sort column of Files. */
export const MEASURE_COLUMN = {
  plays: 'count',
  time: 'totalScrobbleDuration',
} as const satisfies Record<Measure, string>

/** A number of plays, or seconds for `time`. */
export function formatMeasure(value: number, measure: Measure): string {
  return measure === 'plays'
    ? value.toLocaleString('en')
    : formatDuration(value)
}

/** "4.0 / day" or "1h 20m / day". A small number of plays gets one more digit, not to end up as 0.0. */
export function averageText(total: number, days: number, measure: Measure): string {
  const average = total / days
  if (measure === 'time')
    return `${formatDuration(average)} / day`
  const digits = average < 1
    ? 2
    : 1
  return `${average.toLocaleString('en', { minimumFractionDigits: digits, maximumFractionDigits: digits })} / day`
}

export function playsText(count: number): string {
  return `${formatMeasure(count, 'plays')} ${count === 1
    ? 'play'
    : 'plays'}`
}
