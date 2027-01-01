import { z } from 'zod'
import { playerSchema, scrobbleModelSchema } from './scrobbles'

/** What is open in another player window, next to the current scrobble. */
const otherScrobbleSchema = z.object({
  player: playerSchema,
  /** The title, or the file name when there is none. */
  name: z.string(),
  isPlaying: z.boolean(),
  scrobbleDuration: z.number(),
  // Null as in `statusSchema`.
  totalDuration: z.number().nullable(),
  saved: z.boolean(),
})

/** What Discord shows about the current scrobble. The Rust side is `Content` in `discord/presence.rs`. */
export const shownOnDiscordSchema = z.object({
  title: z.string(),
  /** The second line, e.g. `Episode 2`. */
  detail: z.string().nullable(),
  coverUrl: z.string().nullable(),
})
export type ShownOnDiscord = z.infer<typeof shownOnDiscordSchema>

export const statusSchema = z.object({
  message: z.string(),
  currentScrobble: scrobbleModelSchema.nullable(),
  /** Also during a pause, when Discord itself may show nothing any more. Null when it may not be shown there. */
  discord: shownOnDiscordSchema.nullable(),
  // Null before the first poll.
  scrobbleDuration: z.number().nullable(),
  // Also null while the length of the file is unknown, and for a live stream, which has none.
  totalDuration: z.number().nullable(),
  currentScrobbleSaved: z.boolean(),
  // Playing ones first, then those paused last.
  otherScrobbles: z.array(otherScrobbleSchema),
  warnings: z.array(z.string()),
  /** From the settings, as a fraction (0.7). Does not apply to a live stream. */
  percentageRequiredToScrobble: z.number(),
})
export type Status = z.infer<typeof statusSchema>
