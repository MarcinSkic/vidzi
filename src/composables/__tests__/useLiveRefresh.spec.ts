import type { EffectScope } from 'vue'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { isWindowVisible, onScrobblesChanged, onWindowShown } from '@/services/tauri'
import { useLiveRefresh } from '../useLiveRefresh'

vi.mock('@/services/tauri', () => ({
  isWindowVisible: vi.fn(),
  logError: vi.fn(),
  onScrobblesChanged: vi.fn(async () => () => {}),
  onWindowFocused: vi.fn(async () => () => {}),
  onWindowShown: vi.fn(async () => () => {}),
}))

describe('useLiveRefresh', () => {
  const refetch = vi.fn(async () => {})
  let scope: EffectScope
  let changeScrobbles: () => void
  let showWindow: () => void

  beforeEach(async () => {
    vi.useFakeTimers()
    vi.clearAllMocks()
    // The tests run in Node, without a DOM.
    vi.stubGlobal('document', {
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })
    scope = effectScope()
    await scope.run(() => useLiveRefresh({
      refetch,
      isBusy: () => false,
    }))!.start()
    changeScrobbles = vi.mocked(onScrobblesChanged).mock.calls[0]![0]
    showWindow = vi.mocked(onWindowShown).mock.calls[0]![0]
  })

  afterEach(() => {
    scope.stop()
    vi.unstubAllGlobals()
    vi.useRealTimers()
  })

  it('refetches after a change while the window is visible', async () => {
    vi.mocked(isWindowVisible).mockResolvedValue(true)
    changeScrobbles()
    await vi.runAllTimersAsync()
    expect(refetch).toHaveBeenCalledTimes(1)
  })

  it('refetches once, when shown, after changes in a hidden window', async () => {
    vi.mocked(isWindowVisible).mockResolvedValue(false)
    changeScrobbles()
    changeScrobbles()
    await vi.runAllTimersAsync()
    expect(refetch).not.toHaveBeenCalled()

    showWindow()
    showWindow()
    await vi.runAllTimersAsync()
    expect(refetch).toHaveBeenCalledTimes(1)
  })

  it('does not lose a change when the window is shown during the visibility check', async () => {
    let answer: (isVisible: boolean) => void = () => {}
    vi.mocked(isWindowVisible).mockReturnValue(new Promise((resolve) => {
      answer = resolve
    }))
    changeScrobbles()
    showWindow()
    answer(false)
    await vi.runAllTimersAsync()
    expect(refetch).toHaveBeenCalledTimes(1)
  })
})
