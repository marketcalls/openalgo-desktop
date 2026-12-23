import type { ExpiryLookup } from '@/hooks/useExpiryLookup'
import type { StreamStatus } from '@/hooks/useOptionChainLive'

/**
 * Whether a chain is on its way, so the page's skeleton chain is true. The
 * web draws it whenever it has no data, which never ends without an API key
 * or after a lookup that found no expiry (TOOLS-01, TOOLS-02).
 */
export function chainOnItsWay(apiKey: string | null, lookup: ExpiryLookup): boolean {
  return Boolean(apiKey) && (lookup.phase === 'loading' || lookup.phase === 'ready')
}

/** The feed's state in words: how much of the chain streams, or why it is only polled (TOOLS-10). */
export function chainFeedText(feed: {
  isPaused: boolean
  isConnected: boolean
  streamStatus: StreamStatus
  streamingSymbols: number
  requestedSymbols: number
}): string {
  if (feed.isPaused) return 'Paused'
  switch (feed.streamStatus) {
    case 'live':
      return `Streaming ${feed.streamingSymbols} of ${feed.requestedSymbols} symbols`
    case 'waiting':
      return 'Polling, waiting for live prices'
    case 'stale':
      return 'Polling, live prices stalled'
    case 'refused':
      return 'Polling, live prices refused'
    default:
      return feed.isConnected ? 'Polling' : 'Disconnected'
  }
}
