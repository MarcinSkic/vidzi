import { z } from 'zod'

/**
 * What Discord shows for the files of a folder; with `perFile` only those that have their own AniList
 * entry. The Rust side is `ShownText` in `db/discord.rs`.
 */
export const shownTextSchema = z.enum([
  'fileName',
  'title',
  'anilist',
  'perFile',
])
export type ShownText = z.infer<typeof shownTextSchema>

/** An anime on AniList. The Rust side is `AnilistEntry` in `anilist.rs`. */
export const anilistEntrySchema = z.object({
  id: z.number(),
  title: z.string(),
  coverUrl: z.string().nullable(),
})
export type AnilistEntry = z.infer<typeof anilistEntrySchema>

export const discordFolderSchema = z.object({
  /** Also what identifies the folder: no two on the list are the same. */
  path: z.string(),
  shownText: shownTextSchema,
  /** Also there while the file name or title is shown. The same entry can be in several folders. */
  anilist: anilistEntrySchema.nullable(),
  /** Finds the number of the episode. Empty = no number. */
  episodeRegex: z.string(),
})
export type DiscordFolder = z.infer<typeof discordFolderSchema>

/** A file with its own AniList entry, which goes before the setting of its folder. */
export const discordFileSchema = z.object({
  path: z.string(),
  anilist: anilistEntrySchema,
})
export type DiscordFile = z.infer<typeof discordFileSchema>

/** What the user chose about Discord. The Rust side is `DiscordConfig` in `db/discord.rs`. */
export const discordConfigSchema = z.object({
  enabled: z.boolean(),
  folders: z.array(discordFolderSchema),
  /** Also those whose folder is no longer on the list; they are not shown. */
  files: z.array(discordFileSchema),
  defaultEpisodeRegex: z.string(),
})
export type DiscordConfig = z.infer<typeof discordConfigSchema>

/** The videos directly in a folder. The Rust side is `EpisodePreview` in `discord/preview.rs`. */
export const episodePreviewSchema = z.object({
  files: z.array(z.object({
    name: z.string(),
    episode: z.number().nullable(),
  })),
})
export type EpisodePreview = z.infer<typeof episodePreviewSchema>
