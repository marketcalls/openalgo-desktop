/** Fallback cadence where `requestAnimationFrame` is missing, in ms. */
const FRAME_MS = 16

const hasAnimationFrame = typeof requestAnimationFrame === 'function'

/** `callback` before the next paint, or soon where the page has no frames (a test). */
export function requestFrame(callback: () => void): number {
  return hasAnimationFrame ? requestAnimationFrame(callback) : window.setTimeout(callback, FRAME_MS)
}

export function cancelFrame(handle: number): void {
  if (hasAnimationFrame) cancelAnimationFrame(handle)
  else clearTimeout(handle)
}
