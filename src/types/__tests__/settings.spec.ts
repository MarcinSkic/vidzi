import { describe, expect, it } from 'vitest'
import { settingsViewSchema } from '../settings'

const settings = {
  dbPath: null,
  percentageRequiredToScrobble: 0.7,
  liveMinutesRequiredToScrobble: 10,
  vlcPassword: 'secret',
  saveDate: true,
  vlcPort: 9080,
  trackVlc: true,
  trackMpv: true,
  thumbnailSource: 'cover',
  logLevel: 'warn',
  activeDbPath: 'C:\\Vidzi\\tracker.db',
  defaultDbPath: 'C:\\Vidzi\\tracker.db',
  isRestartNeeded: false,
}

describe('settingsViewSchema', () => {
  it.each([
    settings,
    {
      ...settings,
      dbPath: 'D:\\other.db',
      thumbnailSource: 'file',
      isRestartNeeded: true,
    },
    { ...settings, dbPath: '', logLevel: 'off' },
  ])('accepts what Rust sends: dbPath $dbPath', (payload) => {
    expect(settingsViewSchema.parse(payload)).toEqual(payload)
  })

  it.each(Object.keys(settings))('rejects settings without %s', (key) => {
    expect(settingsViewSchema.safeParse({ ...settings, [key]: undefined }).success).toBe(false)
  })

  it.each([
    { thumbnailSource: null },
    { logLevel: 'WARN' },
    { vlcPort: '9080' },
  ])('rejects %o', (change) => {
    expect(settingsViewSchema.safeParse({
      ...settings,
      ...change,
    }).success).toBe(false)
  })

  // The message goes to the log.
  it('does not quote the values in its error', () => {
    const { error } = settingsViewSchema.safeParse({
      ...settings,
      vlcPassword: ['secret'],
      vlcPort: null,
    })
    expect(error?.message).toContain('vlcPassword')
    expect(error?.message).not.toContain('secret')
  })
})
