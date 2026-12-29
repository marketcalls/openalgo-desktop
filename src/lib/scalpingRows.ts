/**
 * Build the position book for the scalping terminal.
 *
 * Combines, per (symbol, exchange, product):
 *  - today's BUY/SELL trades (qty + weighted avg)  -> realized P&L, buy/sell cols
 *  - the current open position (net qty, LTP, avg)  -> unrealized P&L
 *  - the active stop-loss                           -> SL column
 *
 * Pure function (no React/network) so it is unit-testable against the acceptance
 * cases. Rows with netQty 0 are retained when there were trades today so realized
 * P&L stays visible until the session/day resets.
 */
import { findLegSL, type SLState, slKey } from '@/hooks/useTrailingSL'
import { positionProduct } from '@/lib/positionProduct'
import type {
  ScalpingPosition,
  ScalpingPositionRow,
  ScalpingProduct,
  StopIssue,
} from '@/types/scalping'
import type { Position, Trade } from '@/types/trading'

interface Agg {
  symbol: string
  exchange: string
  product: string
  buyQty: number
  sellQty: number
  buyValue: number
  sellValue: number
  posQty?: number
  ltp?: number
  posAvg?: number
}

/**
 * Less than half a paisa is rounding residue of the sums, not money: shown with
 * toFixed(2) it reads as "-0.00" in the loss colour. Desktop addition.
 */
const withoutSubPaisaResidue = (amount: number) => (Math.abs(amount) < 0.005 ? 0 : amount)

const asNumber = (figure: unknown): number | undefined => {
  const isGiven = typeof figure === 'string' ? figure.trim() !== '' : typeof figure === 'number'
  const number = isGiven ? Number(figure) : Number.NaN
  return Number.isFinite(number) ? number : undefined
}

/**
 * Desktop: the position book with its figures as numbers. A Live book gives the
 * average price as text ("83.74"), which has no toFixed() (#1532). A price of 0
 * is what the book holds when the broker gave none.
 */
export function readPositions(positions: Position[]): ScalpingPosition[] {
  return positions.map((p) => ({
    ...p,
    quantity: asNumber(p.quantity),
    average_price: asNumber(p.average_price) || undefined,
    ltp: asNumber(p.ltp) || undefined,
    pnl: asNumber(p.pnl),
  }))
}

/**
 * Desktop: a stop-loss that a price can reach. With only a target OpenAlgo keeps
 * a stop no price reaches (0 for a long, the largest number for a short).
 */
export function isStopPrice(price: number): boolean {
  return price > 0 && price < Number.MAX_SAFE_INTEGER
}

/** Desktop: the stop-loss price a row shows. */
function stopShown(sl: SLState | undefined): number | null {
  return sl && isStopPrice(sl.currentSl) ? sl.currentSl : null
}

/** Desktop: the target price a row shows. */
function targetShown(sl: SLState | undefined): number | null {
  return sl && sl.target > 0 ? sl.target : null
}

/** Desktop: neither a stop-loss nor a target is on it, so there is nothing that could wait or be watched. */
function hasNeither(sl: SLState): boolean {
  return stopShown(sl) === null && targetShown(sl) === null
}

/** Desktop: why a stop does not protect the open side `side`, or nobody can say that it does. */
function stopIssueOf(sl: SLState | undefined, side: ScalpingPositionRow['side']): StopIssue | null {
  if (!sl || side === '-') return null
  const isSet = !hasNeither(sl)
  if (isSet && sl.side !== side) return 'wrong_side'
  const isRetrying = sl.exit?.state === 'retrying'
  // An order nobody has confirmed says more than that the stop waits for it.
  if (sl.exit && !isRetrying) return sl.exit.state
  if (isSet && sl.waitsFor) return 'on_hold'
  // Without prices nothing is tried again.
  return unwatched(sl) ?? (isRetrying ? 'retrying' : null)
}

/** Desktop: nothing is set, or no price reaches what is, or nobody can say that one does. */
function unwatched(sl: SLState): StopIssue | null {
  if (hasNeither(sl)) return 'nothing_set'
  if (sl.watched === undefined) return 'not_known'
  return sl.watched ? null : 'not_watched'
}

/** Desktop: that no price reaches a stop, for a row whose `issue` is another one: neither hides the other. */
function stopAlsoOf(sl: SLState | undefined, issue: StopIssue | null): StopIssue | null {
  if (!sl || issue === null || issue === 'wrong_side') return null
  const also = unwatched(sl)
  return also === issue ? null : also
}

// Order/position events that should refresh the books (event-driven, no polling).
export const BOOK_EVENTS = [
  'order_event',
  'analyzer_update',
  'close_position_event',
  'cancel_order_event',
  'modify_order_event',
  // The broker's later status for a resting order (filled, rejected, cancelled).
  'order_update',
] as const

export function buildPositionRows(
  positions: ScalpingPosition[],
  // Desktop: null while the trades have not been read. What they would tell (the
  // booked P&L, the sum with it, what was bought and sold) is then null in each
  // row, never 0, and there is no row for a leg that is flat by now.
  trades: Trade[] | null,
  slMap: Record<string, SLState>,
  liveLtp?: (symbol: string, exchange: string) => number | undefined,
  // When provided, only instruments in the scalping list (exchange:symbol:product)
  // are included — scopes the book to the scalping strategy, not the whole account.
  trackedKeys?: Set<string>
): ScalpingPositionRow[] {
  const map = new Map<string, Agg>()

  // Desktop: a row has the one word for its product, which its Close and its
  // stop go by, whatever the broker's books call it.
  const ensure = (symbol: string, exchange: string, told: string): Agg => {
    const product = positionProduct(exchange, told)
    const k = slKey(symbol, exchange, product)
    let rec = map.get(k)
    if (!rec) {
      rec = { symbol, exchange, product, buyQty: 0, sellQty: 0, buyValue: 0, sellValue: 0 }
      map.set(k, rec)
    }
    return rec
  }

  // Aggregate today's trades into buy/sell qty + value (for weighted averages).
  for (const t of trades ?? []) {
    const rec = ensure(t.symbol, t.exchange, t.product)
    // Coerce broker numeric fields: live brokers can return these as strings.
    const qty = Math.abs(Number(t.quantity) || 0)
    const px = Number(t.average_price) || 0
    if ((t.action || '').toUpperCase() === 'BUY') {
      rec.buyQty += qty
      rec.buyValue += qty * px
    } else if ((t.action || '').toUpperCase() === 'SELL') {
      rec.sellQty += qty
      rec.sellValue += qty * px
    }
  }

  // Merge open positions (authoritative net qty, live LTP, broker avg).
  for (const p of positions) {
    const rec = ensure(p.symbol, p.exchange, p.product)
    rec.posQty = p.quantity
    rec.ltp = p.ltp
    rec.posAvg = p.average_price
  }

  const fromTrades = <T>(figure: T) => (trades === null ? null : figure)
  const rows: ScalpingPositionRow[] = []
  for (const rec of map.values()) {
    if (trackedKeys && !trackedKeys.has(slKey(rec.symbol, rec.exchange, rec.product))) {
      continue // not part of the scalping list — exclude account-wide positions
    }
    const buyAvg = rec.buyQty > 0 ? rec.buyValue / rec.buyQty : 0
    const sellAvg = rec.sellQty > 0 ? rec.sellValue / rec.sellQty : 0
    // The broker positionbook is authoritative for net qty. Open positions ALWAYS
    // appear in it; a closed position is DROPPED from it (posQty undefined) and must
    // read as flat (0). Deriving net from today's trade imbalance (buyQty - sellQty)
    // would show a PHANTOM open position after a close/F6 when the day's trades are
    // unbalanced (e.g. a carried-over position squared off today) — even though
    // /positions correctly shows flat. So trust the positionbook: absent => 0.
    const netQty = rec.posQty ?? 0
    // Desktop: a price nobody gave is null and shows as --, never as 0, which
    // would read as the whole position lost.
    const ltp = liveLtp?.(rec.symbol, rec.exchange) || rec.ltp || null

    let side: 'BUY' | 'SELL' | '-' = '-'
    let avgPrice: number | null = null
    // Use the BROKER position average for open positions (authoritative for
    // carried-over / partially-closed legs). Today's trade VWAP (buyAvg/sellAvg)
    // is only a fallback when the broker avg is missing — using it for unrealized
    // P&L would misprice positions opened on a prior day or partially closed today.
    if (netQty > 0) {
      side = 'BUY'
      avgPrice = rec.posAvg && rec.posAvg > 0 ? rec.posAvg : buyAvg || null
    } else if (netQty < 0) {
      side = 'SELL'
      avgPrice = rec.posAvg && rec.posAvg > 0 ? rec.posAvg : sellAvg || null
    }
    let unrealizedPnl: number | null = 0
    if (netQty !== 0) {
      unrealizedPnl = ltp === null || avgPrice === null ? null : (ltp - avgPrice) * netQty
    }

    // Realized P&L. When today's trades account for the whole open quantity (no lot
    // carried in from an earlier day), the leg's total is exact: what was sold, less
    // what was bought, plus the open quantity at the LTP. Realized is that total less
    // the unrealized part, so the two always add up to the true MTM. Matching the
    // day's average sell against the day's average buy instead re-prices an earlier
    // partial exit whenever a buy follows it (#2434). A carried lot's cost is not in
    // today's trades, so that case keeps the matched-quantity estimate.
    // Desktop: the total less the unrealized part is written as open quantity at the
    // average (net x LTP - unrealized = net x avg on both sides). The web's form keeps
    // the LTP in, which cancels on paper but not in floating point, so a leg with no
    // exit yet read as a red "-0.00" that came and went with every tick.
    let realizedPnl: number
    const isWholeDay = rec.buyQty - rec.sellQty === netQty && (rec.buyQty > 0 || rec.sellQty > 0)
    if (isWholeDay && (netQty === 0 || avgPrice !== null)) {
      realizedPnl = rec.sellValue - rec.buyValue + netQty * (avgPrice ?? 0)
    } else {
      const realizedQty = Math.min(rec.buyQty, rec.sellQty)
      realizedPnl = realizedQty > 0 ? (sellAvg - buyAvg) * realizedQty : 0
    }
    realizedPnl = withoutSubPaisaResidue(realizedPnl)

    const sl = findLegSL(slMap, rec.symbol, rec.exchange, rec.product as ScalpingProduct)
    const stopIssue = stopIssueOf(sl, side)

    rows.push({
      symbol: rec.symbol,
      exchange: rec.exchange,
      product: rec.product as ScalpingProduct,
      side,
      netQty,
      ltp,
      sl: stopShown(sl),
      target: targetShown(sl),
      trailingStep: sl?.trailingEnabled && sl.trailingStep > 0 ? sl.trailingStep : null,
      stopIssue,
      stopAlso: stopAlsoOf(sl, stopIssue),
      stopWaitsFor: sl?.waitsFor,
      stopExitMessage: sl?.exit?.message,
      realizedPnl: fromTrades(realizedPnl),
      unrealizedPnl,
      totalPnl: fromTrades(unrealizedPnl === null ? null : realizedPnl + unrealizedPnl),
      avgPrice,
      buyQty: fromTrades(rec.buyQty),
      buyAvg: fromTrades(buyAvg),
      sellQty: fromTrades(rec.sellQty),
      sellAvg: fromTrades(sellAvg),
    })
  }

  // Open rows first, then alphabetical — keeps the active positions at the top.
  rows.sort(
    (a, b) =>
      (b.netQty !== 0 ? 1 : 0) - (a.netQty !== 0 ? 1 : 0) || a.symbol.localeCompare(b.symbol)
  )
  return rows
}
