/** Shown instead of a duration or date the backend does not know (yet). */
export const MISSING_VALUE = '—'

const NO_DATE = 'No date'

// They get local days as midnights in UTC, so the time zone does not matter here.
const weekdayFormat = new Intl.DateTimeFormat('en-US', { weekday: 'short', timeZone: 'UTC' })
const monthFormat = new Intl.DateTimeFormat('en-US', { month: 'long', timeZone: 'UTC' })

function pad2(value: number): string {
  return value.toString().padStart(2, '0')
}

/** Whole hours, minutes and seconds; hours are not wrapped into days. `null` = not a duration. */
function splitDuration(seconds: number | null) {
  if (seconds === null || !Number.isFinite(seconds))
    return null
  // Fractions are dropped, negative values shown as 0.
  const whole = Math.max(0, Math.floor(seconds))
  return {
    hours: Math.floor(whole / 3600),
    minutes: Math.floor((whole % 3600) / 60),
    secs: whole % 60,
  }
}

/**
 * Seconds with units: "45s", "23m 05s", or "4h 40m" from one hour up, where seconds no longer matter.
 * For lengths and sums, which without units look like a time of day.
 */
export function formatDuration(seconds: number | null): string {
  const parts = splitDuration(seconds)
  if (parts === null)
    return MISSING_VALUE
  const { hours, minutes, secs } = parts
  if (hours > 0)
    return `${hours}h ${pad2(minutes)}m`
  return minutes > 0
    ? `${minutes}m ${pad2(secs)}s`
    : `${secs}s`
}

/** Seconds as in a player, `m:ss` or `h:mm:ss`: for the progress, which changes every second. */
export function formatClock(seconds: number | null): string {
  const parts = splitDuration(seconds)
  if (parts === null)
    return MISSING_VALUE
  const { hours, minutes, secs } = parts
  return hours > 0
    ? `${hours}:${pad2(minutes)}:${pad2(secs)}`
    : `${minutes}:${pad2(secs)}`
}

/** An RFC 3339 time from the backend (UTC) as local `YYYY-MM-DD HH:mm:ss`. */
export function formatLocalDateTime(isoUtc: string | null): string {
  if (isoUtc === null)
    return MISSING_VALUE

  const date = new Date(isoUtc)
  if (Number.isNaN(date.getTime()))
    return MISSING_VALUE

  const day = `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`
  const time = `${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`
  return `${day} ${time}`
}

/** The local day of an RFC 3339 time as the backend names it, `2026-12-30`; `null` without a date. */
export function localDayKey(isoUtc: string | null): string | null {
  const day = formatLocalDateTime(isoUtc).slice(0, 'YYYY-MM-DD'.length)
  return day === MISSING_VALUE
    ? null
    : day
}

/** The local day of an RFC 3339 time from the backend (UTC), as "Wed, 30 December 2026". */
export function formatLocalDay(isoUtc: string | null): string {
  if (isoUtc === null)
    return NO_DATE

  const date = new Date(isoUtc)
  if (Number.isNaN(date.getTime()))
    return NO_DATE

  const day = Date.UTC(date.getFullYear(), date.getMonth(), date.getDate())
  return `${weekdayFormat.format(day)}, ${date.getDate()} ${monthFormat.format(day)} ${date.getFullYear()}`
}
