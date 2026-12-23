/**
 * Desktop: when a calendar spread may be ranked and traded as live. The web
 * takes the newer of the two legs' times, so one fresh leg made a stale far
 * price look executable (TOOLS-12).
 */

// A leg is considered "live" if its last tick arrived within this window.
const FRESH_MS = 6000

/** When and where a leg's price was last observed. */
export interface LegObservation {
  ts?: number
  /** Where the observation came from: a WebSocket session (its epoch) or REST. */
  source?: 'websocket' | 'rest'
  epoch?: number
}

/**
 * A spread is live only when BOTH legs were observed within FRESH_MS and in
 * the same session (the same WebSocket epoch, or both from REST).
 */
export function legsFresh(
  near: LegObservation | undefined,
  far: LegObservation | undefined,
  now: number
): boolean {
  const live = (q: LegObservation | undefined) =>
    q?.ts != null && q.ts > 0 && now - q.ts >= 0 && now - q.ts < FRESH_MS
  if (!live(near) || !live(far)) return false
  if (near?.source !== far?.source) return false
  return near?.source !== 'websocket' || near?.epoch === far?.epoch
}

/** Rank live spreads first, then by spread; a stale spread is never ranked above a live one. */
export function rankRows<Row extends { fresh: boolean; spreadPct?: number }>(rows: Row[]): Row[] {
  return [...rows].sort((a, b) => {
    if (a.fresh !== b.fresh) return a.fresh ? -1 : 1
    if (a.spreadPct == null && b.spreadPct == null) return 0
    if (a.spreadPct == null) return 1
    if (b.spreadPct == null) return -1
    return b.spreadPct - a.spreadPct
  })
}

/** How long ago a leg was last observed, for the freshness dot. */
export function ageLabel(ms?: number): string {
  if (ms == null) return 'no tick yet'
  return ms < 1000 ? 'just now' : `${Math.round(ms / 1000)}s ago`
}

/** Why Trade is off, for a pair whose legs are not both priced lately. */
export function tradeTitle(row: { hasData: boolean; fresh: boolean }): string | undefined {
  return row.hasData && !row.fresh
    ? 'Both legs need a recent price before this spread can be traded'
    : undefined
}
