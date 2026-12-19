import { z } from 'zod'
import { scrobbleModelSchema } from './scrobbles'

export const statusSchema = z.object({
  message: z.string(),
  currentScrobble: scrobbleModelSchema.nullable(),
  // Null before the first poll.
  scrobbleDuration: z.number().nullable(),
  // Also null while the length of the file is unknown, and for a live stream, which has none.
  totalDuration: z.number().nullable(),
  currentScrobbleSaved: z.boolean(),
  warnings: z.array(z.string()),
})
export type Status = z.infer<typeof statusSchema>
