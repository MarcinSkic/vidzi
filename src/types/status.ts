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

export const statusSchema = z.object({
  message: z.string(),
  currentScrobble: scrobbleModelSchema.nullable(),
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
