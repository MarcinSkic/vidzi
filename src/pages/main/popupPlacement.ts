/** The longer edge of an enlarged thumbnail, in CSS pixels. */
const MAX_EDGE = 1000
/** Between the popup and the thumbnail, and between the popup and the edges of the window. */
const GAP = 8

export interface Size {
  width: number
  height: number
}

/** The part of `DOMRect` that is needed. */
export interface Anchor {
  left: number
  right: number
  top: number
  bottom: number
}

/**
 * Where to show a picture enlarged next to its thumbnail: beside it, on the side where it can be
 * larger, level with its middle, and wholly inside the window. Never larger than the picture itself.
 */
export function popupPlacement(anchor: Anchor, picture: Size, viewport: Size) {
  const roomLeft = anchor.left - 2 * GAP
  const roomRight = viewport.width - anchor.right - 2 * GAP
  const isOnRight = roomRight >= roomLeft
  const scale = Math.max(0, Math.min(
    1,
    MAX_EDGE / Math.max(picture.width, picture.height),
    Math.max(roomLeft, roomRight) / picture.width,
    (viewport.height - 2 * GAP) / picture.height,
  ))
  const width = picture.width * scale
  const height = picture.height * scale
  const centred = (anchor.top + anchor.bottom - height) / 2
  return {
    left: isOnRight
      ? anchor.right + GAP
      : anchor.left - GAP - width,
    top: Math.max(GAP, Math.min(centred, viewport.height - GAP - height)),
    width,
    height,
  }
}
