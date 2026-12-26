import { useCallback, useRef, useState } from 'react'

/**
 * Desktop: keeps the names of requests that have no answer yet, so that their
 * buttons can be off. A request whose name is under way is not sent again: a
 * button that is off by `aria-disabled` still takes a press from the keyboard,
 * and two presses can come before the button is drawn as off.
 */
export function useUnderWay() {
  const names = useRef(new Set<string>())
  const [underWay, setUnderWay] = useState<ReadonlySet<string>>(new Set())
  const track = useCallback(async (name: string, request: () => Promise<void>) => {
    if (names.current.has(name)) return
    names.current.add(name)
    setUnderWay(new Set(names.current))
    try {
      await request()
    } finally {
      names.current.delete(name)
      setUnderWay(new Set(names.current))
    }
  }, [])
  return { underWay, track }
}
