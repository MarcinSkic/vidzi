import type { Measure } from '../measure'
import { describe, expect, it } from 'vitest'
import { chartScale } from '../chartScale'

function labels(max: number, measure: Measure): string {
  return chartScale(max, measure).ticks.map(tick => tick.label).join(' ')
}

describe('chartScale', () => {
  it.each([
    [1, '1'],
    [5, '1 2 3 4 5'],
    [6, '2 4 6'],
    [20, '5 10 15 20'],
    [88, '20 40 60 80 100'],
    [1234, '500 1,000 1,500'],
  ])('up to %i plays', (max, expected) => {
    expect(labels(max, 'plays')).toBe(expected)
    expect(chartScale(max, 'plays').title).toBe('Plays')
  })

  it.each([
    [90, 'Minutes watched', '1 2'],
    [20 * 60, 'Minutes watched', '5 10 15 20'],
    [70 * 60, 'Minutes watched', '15 30 45 60 75'],
    [150 * 60, 'Minutes watched', '30 60 90 120 150'],
    [150 * 60 + 1, 'Hours watched', '1 2 3'],
    [33.5 * 3600, 'Hours watched', '10 20 30 40'],
  ])('up to %d seconds', (max, title, expected) => {
    expect(chartScale(max, 'time').title).toBe(title)
    expect(labels(max, 'time')).toBe(expected)
  })

  it('keeps the values in seconds', () => {
    const scale = chartScale(33.5 * 3600, 'time')
    expect(scale.max).toBe(40 * 3600)
    expect(scale.ticks[0]).toEqual({ value: 10 * 3600, label: '10' })
  })

  it.each([
    0,
    -5,
    Number.NaN,
    Number.POSITIVE_INFINITY,
  ])('has a scale also for %d', (max) => {
    expect(chartScale(max, 'plays').max).toBe(1)
    expect(chartScale(max, 'time')).toMatchObject({ max: 60, title: 'Minutes watched' })
  })

  it('never has more than 5 ticks, the last one at the end, and always contains the value', () => {
    for (let max = 1; max < 1_000_000; max = Math.ceil(max * 1.1)) {
      for (const measure of ['plays', 'time'] as const) {
        const scale = chartScale(max, measure)
        expect(scale.ticks.length).toBeLessThanOrEqual(5)
        expect(scale.ticks.at(-1)?.value).toBe(scale.max)
        expect(scale.max).toBeGreaterThanOrEqual(max)
      }
    }
  })
})
