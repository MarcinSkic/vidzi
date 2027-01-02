import { useEventListener, useMutationObserver, useTimeoutFn } from '@vueuse/core'
import { shallowRef } from 'vue'
import { popupPlacement } from './popupPlacement'

/** Moving over the list must not flash. */
const SHOW_DELAY_MS = 200
/** From one thumbnail to the next, over the gap between them, there is no delay. */
const SWITCH_MS = 300

/** What the popup shows, and where. */
interface ThumbnailPopup extends ReturnType<typeof popupPlacement> {
  url: string
}

/**
 * The enlarged thumbnail under the mouse. It listens on the whole page, so the rows need nothing but
 * `data-thumbnail` on their pictures.
 */
export function useThumbnailPopup() {
  const popup = shallowRef<ThumbnailPopup | null>(null)

  /** The thumbnail under the mouse, and where it was when the popup was shown. */
  let hovered: HTMLImageElement | null = null
  let shownAt: DOMRect | null = null
  let leftAt = 0

  const showDelay = useTimeoutFn(show, SHOW_DELAY_MS, { immediate: false })

  function show(): void {
    // `naturalWidth` is 0 also while another picture is loading in the same element.
    if (!hovered?.isConnected || hovered.naturalWidth === 0)
      return
    shownAt = hovered.getBoundingClientRect()
    popup.value = {
      url: hovered.src,
      ...popupPlacement(
        shownAt,
        { width: hovered.naturalWidth, height: hovered.naturalHeight },
        // Without the scrollbars.
        { width: document.documentElement.clientWidth, height: document.documentElement.clientHeight },
      ),
    }
  }

  /** Until the mouse enters a thumbnail again. */
  function close(): void {
    showDelay.stop()
    hovered = null
    popup.value = null
    leftAt = 0
  }

  function onPointerOver(event: PointerEvent): void {
    const target = event.pointerType === 'mouse' && event.target instanceof HTMLImageElement && 'thumbnail' in event.target.dataset
      ? event.target
      : null
    if (target === hovered)
      return
    const wasShown = popup.value !== null
    const isSwitch = wasShown || Date.now() - leftAt < SWITCH_MS
    const lastLeftAt = leftAt
    close()
    hovered = target
    if (target === null) {
      leftAt = wasShown
        ? Date.now()
        : lastLeftAt
    }
    else if (isSwitch) {
      show()
    }
    else {
      showDelay.start()
    }
  }

  /** A refresh can remove the row, move it from under the mouse, or change its picture. */
  function closeIfChanged(): void {
    if (popup.value === null || hovered === null)
      return
    const { left, top } = hovered.getBoundingClientRect()
    if (!hovered.isConnected || hovered.src !== popup.value.url || left !== shownAt?.left || top !== shownAt.top)
      close()
  }

  useEventListener(document, 'pointerover', onPointerOver)
  useEventListener(document.documentElement, 'pointerleave', close)
  useEventListener(window, ['blur', 'resize'], close)
  // In the capture phase, so that nothing can stop them on their way. A scroll does not even bubble.
  useEventListener(document, [
    'scroll',
    'pointerdown',
    'contextmenu',
    'keydown',
  ], close, { capture: true, passive: true })
  useMutationObserver(
    () => popup.value === null
      ? null
      : document.body,
    closeIfChanged,
    {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['src', 'hidden'],
    },
  )

  return popup
}
