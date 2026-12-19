/** Shown instead of a duration or date the backend does not know (yet). */
export const MISSING_VALUE = '—'

function pad2(value: number): string {
  return value.toString().padStart(2, '0')
}

/**
 * Seconds as `m:ss`, or `h:mm:ss` from one hour up (hours are not wrapped into days, so totals
 * stay readable as "watched hours"). Fractions are dropped, negative values shown as 0.
 */
export function formatDuration(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds))
    return MISSING_VALUE

  const whole = Math.max(0, Math.floor(seconds))
  const hours = Math.floor(whole / 3600)
  const minutes = Math.floor((whole % 3600) / 60)
  const secs = whole % 60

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
