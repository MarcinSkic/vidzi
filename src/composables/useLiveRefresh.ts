import type { UnlistenFn } from '@tauri-apps/api/event'
import { onScopeDispose } from 'vue'
import { errorMessage } from '@/lib/errors'
import { isWindowVisible, logError, onScrobblesChanged, onWindowFocused } from '@/services/tauri'

/** `scrobbles-changed` comes every ~20 s while playing; refetch at most this often. */
const LIVE_REFRESH_INTERVAL_MS = 5000

interface LiveRefreshOptions {
  /** Refetches the shown data; failures are the caller's to handle (it should not throw). */
  refetch: () => Promise<void>
  /** A load is in flight — wait, so a background refresh does not supersede a user's load. */
  isBusy: () => boolean
}

/**
 * Calls `refetch` after `scrobbles-changed` (plan F3 pt 9): only while the window is visible,
 * at most once per interval; a change while hidden gives one refetch when the window is shown.
 * Must be called inside an effect scope (a setup store or component) — it cleans up on dispose.
 */
export function useLiveRefresh({ refetch, isBusy }: LiveRefreshOptions) {
  let unlisteners: UnlistenFn[] = []
  let isStarted = false
  let isDisposed = false
  /** A change arrived while the window was hidden; refetch once it is shown. */
  let isStale = false
  let refreshTimer: ReturnType<typeof setTimeout> | null = null
  let lastRefreshAt = 0

  function schedule(): void {
    if (refreshTimer !== null)
      return // one refresh is already pending and will pick up this change too
    const wait = Math.max(0, lastRefreshAt + LIVE_REFRESH_INTERVAL_MS - Date.now())
    refreshTimer = setTimeout(() => {
      refreshTimer = null
      lastRefreshAt = Date.now()
      if (isBusy())
        schedule()
      else
        void refetch()
    }, wait)
  }

  async function handleScrobblesChanged(): Promise<void> {
    let isVisible = true
    try {
      isVisible = await isWindowVisible()
    }
    catch (error) {
      // Refreshing a hidden window costs a few queries; missing an update would be worse.
      logError(`Checking window visibility failed: ${errorMessage(error)}`)
    }

    if (isVisible)
      schedule()
    else
      isStale = true
  }

  function handleWindowShown(): void {
    if (!isStale)
      return
    isStale = false
    schedule()
  }

  function handleVisibilityChange(): void {
    if (document.visibilityState === 'visible')
      handleWindowShown()
  }

  /** Subscribes; call before the first load so a change during it is not missed. */
  async function start(): Promise<void> {
    if (isStarted)
      return
    isStarted = true

    try {
      const listeners = await Promise.all([
        onScrobblesChanged(() => void handleScrobblesChanged()),
        onWindowFocused(handleWindowShown),
      ])
      if (isDisposed)
        listeners.forEach(stopListening => stopListening())
      else
        unlisteners = listeners
    }
    catch (error) {
      logError(`Subscribing to statistics changes failed: ${errorMessage(error)}`)
    }
    if (!isDisposed)
      document.addEventListener('visibilitychange', handleVisibilityChange)
  }

  onScopeDispose(() => {
    isDisposed = true
    unlisteners.forEach(stopListening => stopListening())
    unlisteners = []
    if (isStarted)
      document.removeEventListener('visibilitychange', handleVisibilityChange)
    if (refreshTimer !== null)
      clearTimeout(refreshTimer)
    refreshTimer = null
  })

  return { start }
}
