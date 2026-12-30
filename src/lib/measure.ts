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

export function playsText(count: number): string {
  return `${formatMeasure(count, 'plays')} ${count === 1
    ? 'play'
    : 'plays'}`
}
