/** A day. The same limit is in Rust (`MAX_PAUSE_MINUTES`). */
export const MAX_PAUSE_MINUTES = 1440

/** What was typed as whole minutes, or `null` when it cannot be used. */
export function parsePauseMinutes(text: string): number | null {
  const trimmed = text.trim()
  if (!/^\d{1,4}$/.test(trimmed))
    return null
  const minutes = Number(trimmed)
  return minutes <= MAX_PAUSE_MINUTES
    ? minutes
    : null
}
