import { z } from 'zod'

// Arguments sent to the statistics commands. They never come back from Rust; the schemas exist
// so the types have a single source and the column lists can be checked at runtime.

export const filtersSchema = z.object({
  /**
   * Matches the file name or the path of a file, not the address of a stream or a disc. Rust `regex`
   * syntax (no lookaround); an invalid pattern makes the command fail.
   */
  fileRegex: z.string().nullable().optional(),
  /** RFC 3339 with any offset; the frontend sends `toISOString()`. */
  fromDate: z.string().nullable().optional(),
  toDate: z.string().nullable().optional(),
  excludeImported: z.boolean().nullable().optional(),
})
export type Filters = z.infer<typeof filtersSchema>

/** Which saved scrobbles to change or delete. */
export const scrobbleTargetSchema = z.discriminatedUnion('kind', [
  z.object({
    kind: z.literal('one'),
    id: z.string(),
  }),
  /** All with this file name and title, whatever the filters. */
  z.object({
    kind: z.literal('matching'),
    fileName: z.string(),
    title: z.string().nullable(),
  }),
  /** A row of Files: only the scrobbles that match the filters. */
  z.object({
    kind: z.literal('file'),
    fileName: z.string(),
    filters: filtersSchema,
  }),
])
export type ScrobbleTarget = z.infer<typeof scrobbleTargetSchema>

/** `null` = leave as it is. */
export const scrobbleChangesSchema = z.object({
  fileName: z.string().nullable(),
  /** An empty one removes the title. */
  title: z.string().nullable(),
  /** A path or an address for all of them; an empty one removes it. */
  location: z.string().nullable(),
  /** Without a new `location`: also put the new name at the end of each path. */
  renameInPath: z.boolean(),
  /** The AniList entries of the files follow their paths. */
  updateAnilist: z.boolean(),
})
export type ScrobbleChanges = z.infer<typeof scrobbleChangesSchema>

export const pageRequestSchema = z.object({
  pageIndex: z.number().int().nonnegative(),
  /** The backend clamps it to 1…1000. */
  pageSize: z.number().int().positive(),
})
export type PageRequest = z.infer<typeof pageRequestSchema>

/** What the chart groups scrobbles by, in local time. */
export const periodSchema = z.enum(['year', 'month', 'day'])
export type Period = z.infer<typeof periodSchema>

/** `name`: folders with the same name in different places are one group. */
export const folderGroupingSchema = z.enum(['fullPath', 'name'])
export type FolderGrouping = z.infer<typeof folderGroupingSchema>

export const sortDirectionSchema = z.enum(['asc', 'desc'])

/** Column names equal the response field names, so they double as table column ids. */
export const historySortColumnSchema = z.enum([
  'playedAt',
  'fileName',
  'title',
  'videoDuration',
  'scrobbleDuration',
])
export type HistorySortColumn = z.infer<typeof historySortColumnSchema>

export const filesSortColumnSchema = z.enum([
  'count',
  'fileName',
  'duration',
  'totalScrobbleDuration',
  'repeatCount',
])
export type FilesSortColumn = z.infer<typeof filesSortColumnSchema>

export const foldersSortColumnSchema = z.enum([
  'folder',
  'fileCount',
  'count',
  'totalScrobbleDuration',
])
export type FoldersSortColumn = z.infer<typeof foldersSortColumnSchema>

export const historySortSchema = z.object({ column: historySortColumnSchema, direction: sortDirectionSchema })
export type HistorySort = z.infer<typeof historySortSchema>

export const filesSortSchema = z.object({ column: filesSortColumnSchema, direction: sortDirectionSchema })
export type FilesSort = z.infer<typeof filesSortSchema>

export const foldersSortSchema = z.object({ column: foldersSortColumnSchema, direction: sortDirectionSchema })
export type FoldersSort = z.infer<typeof foldersSortSchema>
