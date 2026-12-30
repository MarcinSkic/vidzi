import type { EpisodePreview } from '@/types/discord'

/** Longer lists end with "and N more". */
const MAX_LISTED = 10
const MAX_RANGES = 5

export interface EpisodeSummary {
  /** E.g. "12 of 13 files, episodes 1–5, 7–13". */
  text: string
  /** Names of the files without a number, at most `MAX_LISTED`. */
  withoutNumber: string[]
  /** How many more there are. */
  withoutNumberRest: number
  /** E.g. "1 (3 files), 2 (2 files)"; `null` when every number is different. */
  repeated: string | null
}

/** What the window says about the numbers found in a folder. */
export function summarizeEpisodes({ files }: EpisodePreview): EpisodeSummary {
  if (files.length === 0) {
    return {
      text: 'No video files directly in this folder.',
      withoutNumber: [],
      withoutNumberRest: 0,
      repeated: null,
    }
  }

  const withoutNumber: string[] = []
  const filesByEpisode = new Map<number, number>()
  for (const { name, episode } of files) {
    if (episode === null)
      withoutNumber.push(name)
    else
      filesByEpisode.set(episode, (filesByEpisode.get(episode) ?? 0) + 1)
  }
  const episodes = [
    ...filesByEpisode.keys(),
  ].sort((a, b) => a - b)

  let text = `${files.length - withoutNumber.length} of ${countFiles(files.length)}`
  if (episodes.length > 0) {
    text += `, ${episodes.length === 1
      ? 'episode'
      : 'episodes'} ${joinLimited(toRanges(episodes), MAX_RANGES)}`
  }

  const repeated = [...filesByEpisode]
    .filter(([, count]) => count > 1)
    .sort(([a], [b]) => a - b)
    .map(([episode, count]) => `${episode} (${countFiles(count)})`)
  return {
    text,
    withoutNumber: withoutNumber.slice(0, MAX_LISTED),
    withoutNumberRest: Math.max(0, withoutNumber.length - MAX_LISTED),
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
