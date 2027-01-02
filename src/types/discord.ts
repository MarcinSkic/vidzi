import { z } from 'zod'
import { thumbnailSourceSchema } from './settings'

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
  /** The same entry can be in several folders. */
  anilist: anilistEntrySchema.nullable(),
  /** Finds the number of the episode and other parts of a file name. Empty = none of that. */
  nameRegex: z.string(),
  /** The templates of both lines, in the syntax of Jinja. */
  line1: z.string(),
  /** Empty = no second line. */
  line2: z.string(),
  /** The picture of its files in the lists of the window. `null` = as in the settings. */
  thumbnailSource: thumbnailSourceSchema.nullable(),
})
export type DiscordFolder = z.infer<typeof discordFolderSchema>

/** What the window sends about one folder, to be saved or previewed. */
export const folderFormSchema = discordFolderSchema.omit({ path: true })
export type FolderForm = z.infer<typeof folderFormSchema>

/** A file with its own AniList entry, which goes before the one of its folder. */
export const discordFileSchema = z.object({
  path: z.string(),
  anilist: anilistEntrySchema,
})
export type DiscordFile = z.infer<typeof discordFileSchema>

/** What the user chose about Discord. The Rust side is `DiscordConfig` in `db/discord.rs`. */
export const discordConfigSchema = z.object({
  enabled: z.boolean(),
  /** How long a paused file stays on Discord; 0 = it disappears at once. */
  pauseMinutes: z.number().int().nonnegative(),
  folders: z.array(discordFolderSchema),
  /** Also those whose folder is no longer on the list; they are not shown. */
  files: z.array(discordFileSchema),
  defaultNameRegex: z.string(),
})
export type DiscordConfig = z.infer<typeof discordConfigSchema>

export const previewFileSchema = z.object({
  name: z.string(),
  index: z.number().nullable(),
  /** `null` = nothing is shown for the file. */
  line1: z.string().nullable(),
  line2: z.string().nullable(),
})
export type PreviewFile = z.infer<typeof previewFileSchema>

/**
 * What a form would show for the videos directly in a folder. The Rust side is `FolderPreview` in
 * `discord/preview.rs`.
 */
export const folderPreviewSchema = z.object({
  nameRegexError: z.string().nullable(),
  line1Error: z.string().nullable(),
  line2Error: z.string().nullable(),
  /** The named groups of the regex, which the lines can use. Without `index`. */
  groups: z.array(z.string()),
  /** Empty while a field has an error. */
  files: z.array(previewFileSchema),
})
export type FolderPreview = z.infer<typeof folderPreviewSchema>
