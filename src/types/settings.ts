import { z } from 'zod'

/** The picture of a file in the lists: the cover of its AniList entry or the thumbnail made by Windows. */
export const thumbnailSourceSchema = z.enum(['cover', 'file'])
export type ThumbnailSource = z.infer<typeof thumbnailSourceSchema>

export const logLevelSchema = z.enum([
  'off',
  'error',
  'warn',
  'info',
  'debug',
  'trace',
])
export type LogLevel = z.infer<typeof logLevelSchema>

/** The keys of `settings.json`. Rust checks the ranges; a file with a wrong value never gets here. */
export const settingsSchema = z.object({
  /** `null` or empty = the default file. */
  dbPath: z.string().nullable(),
  /** Above 0 and at most 1. */
  percentageRequiredToScrobble: z.number(),
  liveMinutesRequiredToScrobble: z.number(),
  vlcPassword: z.string(),
  saveDate: z.boolean(),
  vlcPort: z.number().int(),
  trackVlc: z.boolean(),
  trackMpv: z.boolean(),
  thumbnailSource: thumbnailSourceSchema,
  logLevel: logLevelSchema,
})
export type Settings = z.infer<typeof settingsSchema>

/** The settings with the databases they are about. The Rust side is `SettingsView` in `settings.rs`. */
export const settingsViewSchema = settingsSchema.extend({
  /** The database opened at start-up, used until the app ends. */
  activeDbPath: z.string(),
  defaultDbPath: z.string(),
  /** The settings point at another database than the one in use. */
  isRestartNeeded: z.boolean(),
})
export type SettingsView = z.infer<typeof settingsViewSchema>
