import { useCallback, useState } from 'react'

/** Whether the trader can scroll the box: a clipped one (overflow hidden) only hides its edge. */
function scrolls(box: HTMLElement) {
  const { overflowX, overflowY } = getComputedStyle(box)
  return (
    (overflowX !== 'hidden' && box.scrollWidth > box.clientWidth) ||
    (overflowY !== 'hidden' && box.scrollHeight > box.clientHeight)
  )
}

/**
 * Desktop: makes a box a keyboard stop while it scrolls, and only then. A wide
 * table in a narrow panel, or a long one of limited height, can otherwise be
 * scrolled by touch or a mouse alone (axe scrollable-region-focusable); one
 * that fits adds no stop.
 */
export function useScrollStop<T extends HTMLElement>() {
  const [stops, setStops] = useState(false)
  const ref = useCallback((box: T | null) => {
    if (!box) return
    const measure = () => setStops(scrolls(box))
    measure()
    // The panel can narrow and the rows can widen, so both are watched.
    const observer = new ResizeObserver(measure)
    observer.observe(box)
    if (box.firstElementChild) observer.observe(box.firstElementChild)
    return () => observer.disconnect()
  }, [])
  return { ref, tabIndex: stops ? 0 : undefined }
}
