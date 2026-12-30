import { describe, expect, it } from 'vitest'
import { updateStatusSchema } from '../update'

describe('updateStatusSchema', () => {
  it.each([
    { kind: 'idle' },
    { kind: 'checking' },
    { kind: 'upToDate' },
    { kind: 'checkFailed', error: 'offline' },
    { kind: 'available', version: '1.3.0', error: null },
    { kind: 'installing', version: '1.3.0' },
  ])('accepts what Rust sends: $kind', (payload) => {
    expect(updateStatusSchema.parse(payload)).toEqual(payload)
  })

  it('rejects an unknown kind and a missing version', () => {
    expect(updateStatusSchema.safeParse({ kind: 'paused' }).success).toBe(false)
    expect(updateStatusSchema.safeParse({ kind: 'available', error: null }).success).toBe(false)
  })
})
