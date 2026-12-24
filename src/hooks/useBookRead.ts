import { useCallback, useMemo, useState } from 'react'
import { useRequestGeneration } from '@/hooks/useRequestGeneration'

/** Rows older than the last refresh: when they were read, and what failed since. */
export interface StaleBook {
  readAt: number
  failedAt: number
  /** The server's own words, when it gave any. */
  reason: string | null
}

interface Reads {
  readAt: number | null
  failure: { at: number; reason: string | null } | null
}

const NOTHING_READ: Reads = { readAt: null, failure: null }

/**
 * The reads of a book (Order Book, Trade Book, Positions, Investor Summary) or
 * of any other list a page shows.
 *
 * Desktop: a refresh that fails takes nothing off the screen. The rows last
 * read stay, and `stale` says when that was; `error` is set only while there
 * are no rows to keep. The web replaces the whole book with the error, so one
 * dropped request hides a trader's open positions. `known` is false until a
 * read succeeded: until then an empty list means nothing.
 *
 * `forget()` is for a change of mode. Live rows are never kept as Analyzer's,
 * nor the reverse, and an answer still on its way from before is dropped.
 */
export function useBookRead(what: string) {
  const requests = useRequestGeneration()
  const [reads, setReads] = useState<Reads>(NOTHING_READ)

  const succeeded = useCallback(() => setReads({ readAt: Date.now(), failure: null }), [])
  const failed = useCallback(
    (reason?: string | null) =>
      setReads(({ readAt }) => ({ readAt, failure: { at: Date.now(), reason: reason || null } })),
    []
  )
  const forget = useCallback(() => {
    requests.invalidate()
    setReads(NOTHING_READ)
  }, [requests])
  const { begin, isCurrent } = requests
  const read = useMemo(
    () => ({ begin, isCurrent, succeeded, failed, forget }),
    [begin, isCurrent, succeeded, failed, forget]
  )

  const { readAt, failure } = reads
  const stale: StaleBook | null =
    failure && readAt !== null ? { readAt, failedAt: failure.at, reason: failure.reason } : null
  const error = failure && !stale ? (failure.reason ?? `Failed to fetch ${what}`) : null
  return { known: readAt !== null, error, stale, read }
}
