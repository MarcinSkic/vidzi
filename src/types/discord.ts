import { z } from 'zod'

/** What Discord shows for the files of a folder. The Rust side is `ShownText` in `db/discord.rs`. */
export const shownTextSchema = z.enum(['fileName', 'title'])
export type ShownText = z.infer<typeof shownTextSchema>

export const discordFolderSchema = z.object({
  /** Also what identifies the folder: no two on the list are the same. */
  path: z.string(),
  shownText: shownTextSchema,
})
export type DiscordFolder = z.infer<typeof discordFolderSchema>

/** What the user chose about Discord. The Rust side is `DiscordConfig` in `db/discord.rs`. */
export const discordConfigSchema = z.object({
  enabled: z.boolean(),
  folders: z.array(discordFolderSchema),
})
export type DiscordConfig = z.infer<typeof discordConfigSchema>
