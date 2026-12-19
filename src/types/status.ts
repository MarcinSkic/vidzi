import { z } from 'zod'
import { scrobbleModelSchema } from './scrobbles'

export const statusSchema = z.object({
  message: z.string(),
  currentScrobble: scrobbleModelSchema.nullable(),
  // Both stay null until VLC reports the length / the scrobble starts counting.
  scrobbleDuration: z.number().nullable(),
  totalDuration: z.number().nullable(),
  currentScrobbleSaved: z.boolean(),
  warnings: z.array(z.string()),
})
export type Status = z.infer<typeof statusSchema>
