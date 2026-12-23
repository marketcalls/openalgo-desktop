import { useEffect, useMemo, useRef } from 'react'

/**
 * Which of a page's requests is the current one.
 *
 * `begin()` starts a request and returns its token; only a token that is
 * still `isCurrent` may change the page (its data, its error, its loading
 * state). `invalidate()` drops every request in flight, for when what the
 * page shows changes identity before the next request starts. Unmounting
 * invalidates too.
 *
 * Desktop: the web's chart pages accept whichever answer lands last, so a
 * slow answer for a previous selection overwrites the current one
 * (TOOLS-07).
 */
export function useRequestGeneration() {
  const generation = useRef(0)
  useEffect(
    () => () => {
      generation.current += 1
    },
    []
  )
  return useMemo(
    () => ({
      begin: () => {
        generation.current += 1
        return generation.current
      },
      isCurrent: (token: number) => token === generation.current,
      invalidate: () => {
        generation.current += 1
      },
    }),
    []
  )
}

/**
 * Drops the request still running when the inputs it was made for change: its
 * answer belongs to the old inputs and must not be drawn under the new ones.
 * `inputs` is a value whose identity changes with them, such as the page's
 * own load callback.
 */
export function useDropOnInputChange(
  requests: ReturnType<typeof useRequestGeneration>,
  inputs: unknown,
  setIsLoading: (loading: boolean) => void
) {
  // biome-ignore lint/correctness/useExhaustiveDependencies: the inputs' identity is the trigger; the body only invalidates
  useEffect(() => {
    requests.invalidate()
    setIsLoading(false)
    // react-doctor-disable-next-line react-doctor/exhaustive-deps -- the inputs' identity is the trigger: any change to them drops the request still running for the old ones, and the body never reads them
  }, [inputs, requests, setIsLoading])
}
