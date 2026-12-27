import { useState } from 'react'
import type { AppMode } from '@/stores/themeStore'

/**
 * Desktop: names the time since the page opened or the mode last changed.
 *
 * In the key of a book it makes that book one read in this time. React Query
 * keeps an answer for a minute, so with the mode alone in the key a page back
 * in Live showed its Live book from before the switch, and a Close from it sold
 * a position that had been closed meanwhile. The mode can also change while the
 * page is not open, so opening it starts a new time too.
 */
export function useModePeriod(mode: AppMode): string {
  const [opened] = useState(() => Date.now())
  const [last, setLast] = useState({ mode, changes: 0 })
  const now = last.mode === mode ? last : { mode, changes: last.changes + 1 }
  if (now !== last) setLast(now)
  return `${opened}:${now.changes}`
}
