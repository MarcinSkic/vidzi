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

/** The current file as a bar. All places are fractions of the file, 0–1. */
const watchedProgressSchema = z.object({
  /** The watched parts from the start of the file to its end; they do not overlap. */
  ranges: z.array(z.object({
    start: z.number(),
    end: z.number(),
  })),
  position: z.number(),
  /**
   * Where the file will count if it is played on without seeking. Null when it ends before that (or too
   * soon after it to be sure), and once it has counted.
   */
  scrobbleAt: z.number().nullable(),
  /** How much of the file has yet to be watched for it to count; 0 once it has counted. */
  missingSeconds: z.number(),
})
export type WatchedProgress = z.infer<typeof watchedProgressSchema>

export const statusSchema = z.object({
  message: z.string(),
  currentScrobble: scrobbleModelSchema.nullable(),
  /** Also during a pause, when Discord itself may show nothing any more. Null when it may not be shown there. */
  discord: shownOnDiscordSchema.nullable(),
  // How much of the file was watched, each part once; for a live broadcast the counted seconds. Null
  // before the first poll.
  scrobbleDuration: z.number().nullable(),
  // Also null while the length of the file is unknown, and for a live stream, which has none.
  totalDuration: z.number().nullable(),
  /** Null whenever `totalDuration` is. */
  progress: watchedProgressSchema.nullable(),
  currentScrobbleSaved: z.boolean(),
  // Playing ones first, then those paused last.
  otherScrobbles: z.array(otherScrobbleSchema),
  warnings: z.array(z.string()),
})
export type Status = z.infer<typeof statusSchema>
