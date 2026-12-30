import type { Measure } from './measure'

export interface ChartTick {
  /** In the unit of the data: plays or seconds. */
  value: number
  label: string
}

export interface ChartScale {
  /** The value at the end of the scale; never 0, so it is safe to divide by. */
  max: number
  /** After 0, up to `max`. */
  ticks: ChartTick[]
  /** The name of the axis. */
  title: string
}

/** Without the start of the scale at 0. */
const MAX_TICKS = 5

const SECONDS_PER_MINUTE = 60
const SECONDS_PER_HOUR = 3600
const MINUTE_STEPS = [1, 5, 10, 15, 30]

/** The smallest of 1, 2, 5, 10, 20, 50… with which the scale has few enough ticks. */
function roundStep(max: number): number {
  let magnitude = 1
  while (true) {
    for (const digit of [1, 2, 5]) {
      const step = digit * magnitude
      if (max <= step * MAX_TICKS)
        return step
    }
    magnitude *= 10
  }
}

function buildScale(max: number, step: number, unit: number, title: string): ChartScale {
  const tickCount = Math.max(1, Math.ceil(max / step))
  return {
    max: tickCount * step * unit,
    ticks: Array.from({ length: tickCount }, (_, index) => {
      const value = (index + 1) * step
      return {
        value: value * unit,
        label: value.toLocaleString('en'),
      }
    }),
    title,
  }
}

/** A scale with round numbers for bars up to `maxValue` (plays, or seconds for `time`). */
export function chartScale(maxValue: number, measure: Measure): ChartScale {
  const max = Number.isFinite(maxValue)
    ? Math.max(0, maxValue)
    : 0

  if (measure === 'plays')
    return buildScale(max, roundStep(max), 1, 'Plays')

  const minutes = max / SECONDS_PER_MINUTE
  const minuteStep = MINUTE_STEPS.find(step => minutes <= step * MAX_TICKS)
  if (minuteStep !== undefined)
    return buildScale(minutes, minuteStep, SECONDS_PER_MINUTE, 'Minutes watched')

  const hours = max / SECONDS_PER_HOUR
  return buildScale(hours, roundStep(hours), SECONDS_PER_HOUR, 'Hours watched')
}
