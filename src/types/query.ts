import { z } from 'zod'

// Arguments sent to the statistics commands. They never come back from Rust; the schemas exist
// so the types have a single source and the column lists can be checked at runtime.

export const filtersSchema = z.object({
  /** Rust `regex` syntax (no lookaround); an invalid pattern makes the command fail. */
  fileNameRegex: z.string().nullable().optional(),
  /** RFC 3339 with any offset; the frontend sends `toISOString()`. */
  fromDate: z.string().nullable().optional(),
  toDate: z.string().nullable().optional(),
  excludeImported: z.boolean().nullable().optional(),
})
export type Filters = z.infer<typeof filtersSchema>

export const pageRequestSchema = z.object({
  pageIndex: z.number().int().nonnegative(),
  /** The backend clamps it to 1…1000. */
  pageSize: z.number().int().positive(),
})
export type PageRequest = z.infer<typeof pageRequestSchema>

/** What the chart groups scrobbles by, in local time. */
export const periodSchema = z.enum(['year', 'month', 'day'])
export type Period = z.infer<typeof periodSchema>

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

export const historySortSchema = z.object({ column: historySortColumnSchema, direction: sortDirectionSchema })
export type HistorySort = z.infer<typeof historySortSchema>

export const filesSortSchema = z.object({ column: filesSortColumnSchema, direction: sortDirectionSchema })
export type FilesSort = z.infer<typeof filesSortSchema>
