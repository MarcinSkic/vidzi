import { describe, expect, it } from 'vitest'
import { popupPlacement } from '../popupPlacement'

const viewport = { width: 1400, height: 750 }

function thumbnailAt(left: number, top: number) {
  return {
    left,
    right: left + 48,
    top,
    bottom: top + 40,
  }
}

describe('popupPlacement', () => {
  it('shows a small picture in its own size, level with the thumbnail', () => {
    expect(popupPlacement(thumbnailAt(30, 300), { width: 256, height: 144 }, viewport)).toEqual({
      left: 86,
      top: 248,
      width: 256,
      height: 144,
    })
  })

  it('makes the longer edge at most 1000 px', () => {
    const { width, height } = popupPlacement(thumbnailAt(30, 300), { width: 4000, height: 2000 }, viewport)
    expect([width, height]).toEqual([1000, 500])
    const tall = popupPlacement(thumbnailAt(30, 300), { width: 1000, height: 2000 }, { width: 1400, height: 2000 })
    expect([tall.width, tall.height]).toEqual([500, 1000])
  })

  it.each([
    ['above the window', -20],
    ['in the first row', 0],
    ['in the last row', 740],
  ])('keeps a high picture inside the window for a thumbnail %s', (_, top) => {
    const placed = popupPlacement(thumbnailAt(30, top), { width: 460, height: 690 }, viewport)
    expect(placed.top).toBeGreaterThanOrEqual(8)
    expect(placed.top + placed.height).toBeLessThanOrEqual(742)
  })

  it('makes the picture smaller rather than cover the thumbnail, in the same proportions', () => {
    const placed = popupPlacement(thumbnailAt(197, 300), { width: 1600, height: 900 }, { width: 800, height: 600 })
    expect(placed.left).toBe(253)
    expect(placed.left + placed.width).toBe(792)
    expect(placed.width / placed.height).toBeCloseTo(16 / 9)
  })

  it('goes to the left when there is more room', () => {
    const placed = popupPlacement(thumbnailAt(1000, 300), { width: 800, height: 400 }, viewport)
    expect(placed.left + placed.width).toBe(992)
  })
})
