import { describe, expect, it } from 'vitest'
import { formatMeasure, playsText } from '../measure'

describe('formatMeasure', () => {
  it('formats plays as a number and time as a duration', () => {
    expect(formatMeasure(3600, 'plays')).toBe('3,600')
    expect(formatMeasure(3600, 'time')).toBe('1:00:00')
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
