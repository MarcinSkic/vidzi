// Texts of the status messages, as written by `scrobbler/engine.rs` (progress) and
// `scrobbler/tracker.rs` (nothing playing, no player tracked). They are matched only to avoid saying the same thing
// twice, so a change on the Rust side at worst shows a line too many.
export const PROGRESS_MESSAGE_PREFIX = 'Scrobble progress:'
export const NOTHING_PLAYING_MESSAGE = 'Nothing is playing'
export const NO_PLAYER_TRACKED_MESSAGE = 'No player is tracked'

/** The progress message only repeats what the bar with its threshold already shows. */
export function isMessageShown(message: string, hasProgressBar: boolean): boolean {
  return !(hasProgressBar && message.startsWith(PROGRESS_MESSAGE_PREFIX))
}

/** "Nothing is being scrobbled." under a message that says no less. */
export function isNothingScrobbledShown(message: string): boolean {
  return message !== NOTHING_PLAYING_MESSAGE && message !== NO_PLAYER_TRACKED_MESSAGE
}
