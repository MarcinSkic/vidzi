import { z } from 'zod'

// Durations are not range-checked: the database has no CHECK on them and history converted
// from VLC Tracker (the old version) is copied as-is, so one odd legacy value must not fail a
// whole page. `formatDuration` shows negatives as 0.

/** Whole seconds (`i64` in Rust, truncated from the stored value). */
const secondsSchema = z.number().int()

/** Seconds as `f64` in Rust — sums and averages, not necessarily whole. */
const fractionalSecondsSchema = z.number()

/** UTC time as Rust writes it: `2026-12-01T12:15:01.192Z`. */
const utcDateTimeSchema = z.iso.datetime()

export const playerSchema = z.enum(['vlc', 'mpv'])

export const scrobbleModelSchema = z.object({
  // Shape only (`z.guid()`), not the RFC version/variant bits: ids converted from VLC Tracker
  // (the old version) are GUIDs that need not have them.
  id: z.guid(),
  fileName: z.string(),
  title: z.string().nullable(),
  inRepeat: z.boolean(),
  videoDuration: secondsSchema.nullable(),
  scrobbleDuration: secondsSchema.nullable(),
  playedAt: utcDateTimeSchema.nullable(),
  createdAt: utcDateTimeSchema,
  // `null` = unknown, as in all rows from before these fields existed.
  source: z.enum(['file', 'stream', 'disc']).nullable(),
  /** Full path or URL. */
  location: z.string().nullable(),
  live: z.boolean().nullable(),
  player: playerSchema.nullable(),
})
export type ScrobbleModel = z.infer<typeof scrobbleModelSchema>

/**
 * The newest scrobble of the group with the path of a file, whose thumbnail stands for the group;
 * `null` = none has one.
 */
const thumbnailScrobbleIdSchema = z.guid().nullable()

export const groupedByFileSchema = z.object({
  fileName: z.string(),
  /** Average length of the file, ignoring unknown lengths. */
  duration: fractionalSecondsSchema.nullable(),
  totalScrobbleDuration: fractionalSecondsSchema,
  repeatCount: z.number().int().nonnegative(),
  count: z.number().int().nonnegative(),
  thumbnailScrobbleId: thumbnailScrobbleIdSchema,
})
export type GroupedByFile = z.infer<typeof groupedByFileSchema>

/** The files directly in one folder, without its subfolders. */
export const groupedByFolderSchema = z.object({
  /** Its path or only its name, as asked for with `FolderGrouping`. */
  folder: z.string(),
  /** Different files, by their paths. */
  fileCount: z.number().int().positive(),
  count: z.number().int().positive(),
  totalScrobbleDuration: fractionalSecondsSchema,
  thumbnailScrobbleId: thumbnailScrobbleIdSchema,
})
export type GroupedByFolder = z.infer<typeof groupedByFolderSchema>

/** A file with its own AniList entry among the chosen scrobbles. */
export const ownEntrySchema = z.object({
  path: z.string(),
  /** Its scrobbles among the chosen ones, and in the whole history. */
  count: z.number().int().positive(),
  total: z.number().int().nonnegative(),
  /** Those of `count` whose path ends exactly with the file name, so `renameInPath` changes it. */
  renamable: z.number().int().nonnegative(),
})
export type OwnEntry = z.infer<typeof ownEntrySchema>

/** What an edit or a deletion would reach. */
export const targetSummarySchema = z.object({
  count: z.number().int().nonnegative(),
  /** The title they all have; `null` when they have none, or not the same one. */
  title: z.string().nullable(),
  hasSeveralTitles: z.boolean(),
  /** As with the title. A missing one counts as different from the others. */
  location: z.string().nullable(),
  hasSeveralLocations: z.boolean(),
  /** At least one of the paths ends with the file name. */
  canRenameInPath: z.boolean(),
  ownEntries: z.array(ownEntrySchema),
})
export type TargetSummary = z.infer<typeof targetSummarySchema>

export const totalTimeSchema = z.object({
  totalVideoDuration: fractionalSecondsSchema,
  totalScrobbleDuration: fractionalSecondsSchema,
})
export type TotalTime = z.infer<typeof totalTimeSchema>

export const periodStatsSchema = z.object({
  /** A local year, month or day, as asked for: `2026`, `2026-12` or `2026-12-30`. */
  period: z.string().regex(/^\d{4}(?:-\d{2}){0,2}$/),
  count: z.number().int().nonnegative(),
  totalScrobbleDuration: fractionalSecondsSchema,
})
export type PeriodStats = z.infer<typeof periodStatsSchema>

export const scrobblesByPeriodSchema = z.object({
  /** Ascending; periods without scrobbles are left out. */
  periods: z.array(periodStatsSchema),
  /** Matching scrobbles without a date, which belong to no period. */
  undated: z.number().int().nonnegative(),
  /** The local day of the first scrobble with a date; `null` = there is none. */
  firstDay: z.iso.date().nullable(),
})
export type ScrobblesByPeriod = z.infer<typeof scrobblesByPeriodSchema>

/** One page of a list plus the number of rows matching the filters (for the page count). */
function pageResultSchema<T extends z.ZodType>(itemSchema: T) {
  return z.object({
    items: z.array(itemSchema),
    total: z.number().int().nonnegative(),
  })
}

export const scrobblesPageSchema = pageResultSchema(scrobbleModelSchema).extend({
  /**
   * The local days of the items, each with all its matching scrobbles, also those on other pages.
   * Empty when the page is not sorted by date.
   */
  days: z.array(periodStatsSchema),
})
export type ScrobblesPage = z.infer<typeof scrobblesPageSchema>

export const filesPageSchema = pageResultSchema(groupedByFileSchema)
export type FilesPage = z.infer<typeof filesPageSchema>

export const foldersPageSchema = pageResultSchema(groupedByFolderSchema).extend({
  /** Matching scrobbles in no folder: streams, discs, and those without a path. */
  withoutFolder: z.number().int().nonnegative(),
})
export type FoldersPage = z.infer<typeof foldersPageSchema>
