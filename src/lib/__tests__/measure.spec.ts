import { describe, expect, it } from 'vitest'
import { averageText, formatMeasure, playsText } from '../measure'

describe('formatMeasure', () => {
  it('formats plays as a number and time as a duration', () => {
    expect(formatMeasure(3600, 'plays')).toBe('3,600')
    expect(formatMeasure(3600, 'time')).toBe('1h 00m')
  })
})

describe('playsText', () => {
  it.each([
    [0, '0 plays'],
    [1, '1 play'],
    [1234, '1,234 plays'],
  ])('%i', (count, expected) => {
    expect(playsText(count)).toBe(expected)
  })
})

describe('averageText', () => {
  it.each([
    [120, 30, '4.0 / day'],
    [20, 9, '2.2 / day'],
    [3, 365, '0.01 / day'],
    [20000, 2, '10,000.0 / day'],
  ])('%i plays in %i days', (total, days, expected) => {
    expect(averageText(total, days, 'plays')).toBe(expected)
  })

  it('gives time as a duration', () => {
    expect(averageText(9600, 2, 'time')).toBe('1h 20m / day')
  })
})
