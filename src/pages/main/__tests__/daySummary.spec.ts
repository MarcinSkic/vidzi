import type { ScrobbleModel } from '@/types/scrobbles'
import { expect, it } from 'vitest'
import { daySummary } from '../daySummary'

const days = [
  { period: '2026-12-30', count: 12, totalScrobbleDuration: 12310 },
]

function playedAt(localTime: string | null): ScrobbleModel {
  return {
    id: '3f2b8c1e-5d4a-4b6f-9c7e-1a2b3c4d5e6f',
    fileName: 'a.mkv',
    title: null,
    inRepeat: false,
    videoDuration: null,
    scrobbleDuration: null,
    playedAt: localTime === null
      ? null
      : new Date(localTime).toISOString(),
    createdAt: '2026-12-30T12:00:00.000Z',
    source: null,
    location: null,
    live: null,
    player: null,
  }
}

it.each([
  ['2026-12-30T00:00:00', '3h 25m watched · 12 plays'],
  ['2026-12-30T23:59:59', '3h 25m watched · 12 plays'],
  ['2026-12-31T00:00:00', null],
  [null, null],
])('daySummary: %s', (time, expected) => {
  expect(daySummary(playedAt(time), days)).toBe(expected)
})
