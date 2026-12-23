/** What one saved strategy adds to its watchlist's cumulative P&L. */
export interface EntryPnl {
  /** Zero when `priced` is false: read it only with that. */
  pnl: number
  /** False while an open leg has no price, so the P&L is not known. */
  priced: boolean
}

/**
 * A watchlist's cumulative P&L over the strategies whose P&L is known, and
 * how many are not. `total` is null when none is known.
 *
 * Desktop: the web counts a leg with no price as zero.
 */
export function watchlistTotal(entries: EntryPnl[]): { total: number | null; unpriced: number } {
  const known = entries.filter((e) => e.priced)
  return {
    total: known.length > 0 ? known.reduce((sum, e) => sum + e.pnl, 0) : null,
    unpriced: entries.length - known.length,
  }
}
