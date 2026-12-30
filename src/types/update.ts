import { z } from 'zod'

/** What is known about a newer version. The Rust side is `UpdateStatus` in `updater.rs`. */
export const updateStatusSchema = z.discriminatedUnion('kind', [
  z.object({
    kind: z.literal('idle'),
  }),
  // These three come only when the user asked for the check in the tray menu.
  z.object({
    kind: z.literal('checking'),
  }),
  z.object({
    kind: z.literal('upToDate'),
  }),
  z.object({
    kind: z.literal('checkFailed'),
    error: z.string(),
  }),
  z.object({
    kind: z.literal('available'),
    version: z.string(),
    /** Why the last attempt to install it failed. */
    error: z.string().nullable(),
  }),
  z.object({
    kind: z.literal('installing'),
    version: z.string(),
  }),
])
export type UpdateStatus = z.infer<typeof updateStatusSchema>
