import { useCallback, useState } from 'react'

/**
 * Desktop: makes a box a keyboard stop while it scrolls sideways, and only
 * then. A wide table in a narrow panel can otherwise be scrolled by touch or a
 * mouse alone (axe scrollable-region-focusable); one that fits adds no stop.
 */
export function useSidewaysScrollStop<T extends HTMLElement>() {
  const [scrolls, setScrolls] = useState(false)
  const ref = useCallback((box: T | null) => {
    if (!box) return
    const measure = () => setScrolls(box.scrollWidth > box.clientWidth)
    measure()
    // The panel can narrow and the rows can widen, so both are watched.
    const observer = new ResizeObserver(measure)
    observer.observe(box)
    if (box.firstElementChild) observer.observe(box.firstElementChild)
    return () => observer.disconnect()
  }, [])
  return { ref, tabIndex: scrolls ? 0 : undefined }
}
