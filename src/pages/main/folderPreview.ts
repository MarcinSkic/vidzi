import type { PreviewFile } from '@/types/discord'

/** Longer lists end with "and N more". */
const MAX_LISTED = 10
const MAX_RANGES = 5

export interface PreviewSummary {
  /** E.g. "11 of 13 files would be shown." */
  text: string
  /** E.g. "Episode numbers in 12 of 13 files: 1–5, 7–13"; `null` when the lines have no number. */
  numbers: string | null
  /** E.g. "1 (3 files), 2 (2 files)"; `null` when every number is different, or not used. */
  repeated: string | null
  /** At most `MAX_LISTED`, the ones with something missing first. */
  files: PreviewFile[]
  /** How many more there are. */
  rest: number
}

/** What the window says about the files of a folder. The lines are the templates that gave `files`. */
export function summarizePreview(files: PreviewFile[], line1: string, line2: string): PreviewSummary {
  if (files.length === 0) {
    return {
      text: 'No video files directly in this folder.',
      numbers: null,
      repeated: null,
      files: [],
      rest: 0,
    }
  }

  const shownCount = files.filter(file => file.line1 !== null).length
  const isNumberUsed = usesField(line1, 'index') || usesField(line2, 'index')
  return {
    text: `${shownCount} of ${countFiles(files.length)} would be shown.`,
    ...(isNumberUsed
      ? summarizeNumbers(files)
      : { numbers: null, repeated: null }),
    files: withProblemsFirst(files, line2.trim() !== '').slice(0, MAX_LISTED),
    rest: Math.max(0, files.length - MAX_LISTED),
  }
}

/** Whether a template reads the field: not the same word in plain text or in quotes. */
export function usesField(template: string, field: string): boolean {
  const blocks = template.match(/\{\{.*?\}\}|\{%.*?%\}/gs) ?? []
  return blocks.some(block => block
    .replace(/'[^']*'|"[^"]*"/g, ' ')
    // Not after `.` or `|`: `loop.index` is something else, and `|title` is a filter.
    .match(/(?<![\w.]|\|\s*)[a-z_]\w*/gi)
    ?.includes(field))
}

/** Files that show nothing, then those without the second line, then the rest, each sorted as before. */
function withProblemsFirst(files: PreviewFile[], hasSecondLine: boolean): PreviewFile[] {
  function rank(file: PreviewFile): number {
    if (file.line1 === null)
      return 0
    return hasSecondLine && file.line2 === null
      ? 1
      : 2
  }
  return [...files].sort((a, b) => rank(a) - rank(b))
}

function summarizeNumbers(files: PreviewFile[]): Pick<PreviewSummary, 'numbers' | 'repeated'> {
  const filesByNumber = new Map<number, number>()
  let numberedCount = 0
  for (const { index } of files) {
    if (index === null)
      continue
    numberedCount++
    filesByNumber.set(index, (filesByNumber.get(index) ?? 0) + 1)
  }
  const sorted = [...filesByNumber].sort(([a], [b]) => a - b)

  let numbers = `Episode numbers in ${numberedCount} of ${countFiles(files.length)}`
  if (sorted.length > 0)
    numbers += `: ${joinLimited(toRanges(sorted.map(([number]) => number)), MAX_RANGES)}`

  const repeated = sorted
    .filter(([, count]) => count > 1)
    .map(([number, count]) => `${number} (${countFiles(count)})`)
  return {
    numbers,
    repeated: repeated.length > 0
      ? joinLimited(repeated, MAX_LISTED)
      : null,
  }
}

function countFiles(count: number): string {
  return count === 1
    ? '1 file'
    : `${count} files`
}

/** `[1, 2, 3, 5]` → `['1–3', '5']`. The numbers are sorted and different. */
function toRanges(numbers: number[]): string[] {
  const ranges: { from: number, to: number }[] = []
  for (const number of numbers) {
    const last = ranges.at(-1)
    if (last !== undefined && number === last.to + 1)
      last.to = number
    else
      ranges.push({ from: number, to: number })
  }
  return ranges.map(({ from, to }) => from === to
    ? String(from)
    : `${from}–${to}`)
}

function joinLimited(items: string[], max: number): string {
  const rest = items.length - max
  return items.slice(0, max).join(', ') + (rest > 0
    ? ` and ${rest} more`
    : '')
}
