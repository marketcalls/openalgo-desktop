/**
 * useTrailingSL — stop-loss / target / trailing-SL CONFIG + DISPLAY for the scalping terminal.
 *
 * The actual engine that watches ticks, trails the stop, and fires exits now runs
 * SERVER-SIDE (services/scalping_risk_monitor_service.py) so it keeps working even
 * after the user navigates away from /scalping or closes the browser. This hook is
 * therefore deliberately NOT an executor — it only:
 *  - loads the active SL states for display (position book SL/TP/TSL columns), and
 *    polls them so server-side trailing updates + auto-clears are reflected live;
 *  - persists SL config (setSL) / clears it (clearSL) to the backend, which the
 *    server monitor then enforces.
 *
 * This split removes the double-exit risk of having both a browser engine and a
 * server engine firing. `evaluateTrail` is kept exported (unit tests + the server
 * port mirror its logic). Long legs (BUY) trail with the stop below price; short
 * legs (SELL) mirror it.
 */
import { useCallback, useEffect, useInsertionEffect, useRef, useState } from 'react'
import { scalpingApi } from '@/api/scalping'
import { positionProduct } from '@/lib/positionProduct'
import { followStoredMode, modeRefusal, requestMode } from '@/lib/scalpingMode'
import { isBookOf } from '@/lib/trading/bookMode'
import type { AppMode } from '@/stores/themeStore'
import type {
  ScalpingAction,
  ScalpingProduct,
  ScalpingSLState,
  StopExitState,
} from '@/types/scalping'
import { showToast } from '@/utils/toast'
import { useOrderEventRefresh } from './useOrderEventRefresh'
import { useRequestGeneration } from './useRequestGeneration'

const MIN_TRAIL_PROFIT = 1 // don't trail until >= 1 rupee in profit
// Desktop: a request whose answer was lost may have done its work, and an earlier stop may be
// there still, so neither says more than OpenAlgo knows. The row shows what the server holds.
const SL_NOT_SAVED =
  'OpenAlgo did not confirm the stop-loss or the target. Unless its row shows a stop-loss, treat this position as not protected, and try again.'
const SL_NOT_REMOVED =
  'OpenAlgo did not confirm the removal. Treat the stop-loss or the target as active as long as the row shows it, and try again.'
const STAY = { duration: Number.POSITIVE_INFINITY }

/** Desktop: how often the stops are read again, as no event tells of a stop that lost its prices. */
export const STOPS_READ_AGAIN_MS = 10_000
/** Desktop: the same while OpenAlgo has not said yet whether a stop is watched. */
export const STOPS_NOT_KNOWN_READ_AGAIN_MS = 2_000

export interface SLState {
  symbol: string
  exchange: string
  product: ScalpingProduct
  side: ScalpingAction
  entry: number
  quantity: number
  initialSl: number
  trailingEnabled: boolean
  trailingStep: number
  highestPrice: number
  lowestPrice: number
  currentSl: number
  target: number // take-profit price (0 = no target)
  active: boolean
  // Desktop: whether prices reach the stop. Undefined is not known, never watched.
  watched?: boolean
  // Desktop: the order it waits for before it sends anything, if any.
  waitsFor?: string
  // Desktop: an exit of it that has not got through, if any.
  exit?: { state: StopExitState; message: string }
}

type TrailLevel = 'highestPrice' | 'lowestPrice' | 'currentSl'

/** Desktop: a stop to save. Trail levels left out stay where OpenAlgo has them. */
export type StopToSave = Omit<SLState, TrailLevel | 'watched' | 'waitsFor' | 'exit'> &
  Partial<Pick<SLState, TrailLevel>>

// Keyed by exchange:symbol:product to match the DB uniqueness
// (database/scalping_db.py UniqueConstraint) and avoid MIS/NRML collisions.
// Desktop: by the one word for the product, as a broker's row may have another.
export function slKey(symbol: string, exchange: string, product: string): string {
  return `${exchange}:${symbol}:${positionProduct(exchange, product)}`
}

// Find the active SL for a specific leg + product (matches the DB scoping, so an
// MIS and an NRML SL on the same strike are never confused).
export function findLegSL(
  slMap: Record<string, SLState>,
  symbol: string,
  exchange: string,
  product: string
): SLState | undefined {
  return slMap[slKey(symbol, exchange, product)]
}

function fromBackend(s: ScalpingSLState): SLState {
  const entry = s.entry_price ?? 0
  return {
    symbol: s.symbol,
    exchange: s.exchange,
    product: s.product,
    side: s.side,
    entry,
    quantity: s.quantity ?? 0,
    initialSl: s.initial_sl ?? entry,
    trailingEnabled: s.trailing_enabled ?? false,
    trailingStep: s.trailing_step ?? 0,
    highestPrice: s.highest_price ?? entry,
    lowestPrice: s.lowest_price ?? entry,
    currentSl: s.current_sl ?? s.initial_sl ?? entry,
    target: s.target ?? 0,
    active: s.is_active ?? true,
    watched: s.watched ?? undefined,
    waitsFor: s.waits_for ?? undefined,
    exit: s.exit_state ? { state: s.exit_state, message: s.exit_message ?? '' } : undefined,
  }
}

/** The server's reason when it refuses the stop itself; null when it only could not save it. */
function stopRefusal(e: unknown): string | null {
  const answer = (e as { response?: { status?: number; data?: { message?: string } } }).response
  return (answer?.status === 409 && answer.data?.message) || null
}

function toBackend(
  s: StopToSave
): Partial<ScalpingSLState> & Pick<ScalpingSLState, 'symbol' | 'exchange' | 'product'> {
  return {
    symbol: s.symbol,
    exchange: s.exchange,
    product: s.product,
    side: s.side,
    entry_price: s.entry,
    quantity: s.quantity,
    initial_sl: s.initialSl,
    trailing_enabled: s.trailingEnabled,
    trailing_step: s.trailingStep,
    highest_price: s.highestPrice,
    lowest_price: s.lowestPrice,
    current_sl: s.currentSl,
    target: s.target,
    is_active: s.active,
  }
}

/**
 * Pure trail evaluation. For a long (BUY) leg the stop sits below price and only
 * rises; for a short (SELL) leg it sits above price and only falls.
 * Returns the updated state and whether the stop was breached by this tick.
 */
export function evaluateTrail(
  sl: SLState,
  ltp: number
): { next: SLState; breached: boolean; reason: 'sl' | 'target' | null } {
  if (sl.side === 'SELL') {
    const lowest = Math.min(sl.lowestPrice ?? sl.entry, ltp)
    let currentSl = sl.currentSl
    if (sl.trailingEnabled && sl.trailingStep > 0 && sl.entry - ltp >= MIN_TRAIL_PROFIT) {
      const candidate = lowest + sl.trailingStep
      if (candidate < currentSl) currentSl = candidate
    }
    const slHit = ltp >= currentSl // short: stop sits ABOVE price
    const targetHit = sl.target > 0 && ltp <= sl.target // short: target BELOW price
    return {
      next: { ...sl, lowestPrice: lowest, currentSl },
      breached: slHit || targetHit,
      reason: slHit ? 'sl' : targetHit ? 'target' : null,
    }
  }

  // Long leg (BUY)
  const highest = Math.max(sl.highestPrice ?? sl.entry, ltp)
  let currentSl = sl.currentSl
  if (sl.trailingEnabled && sl.trailingStep > 0 && ltp - sl.entry >= MIN_TRAIL_PROFIT) {
    const candidate = highest - sl.trailingStep
    if (candidate > currentSl) currentSl = candidate
  }
  const slHit = ltp <= currentSl // long: stop sits BELOW price
  const targetHit = sl.target > 0 && ltp >= sl.target // long: target ABOVE price
  return {
    next: { ...sl, highestPrice: highest, currentSl },
    breached: slHit || targetHit,
    reason: slHit ? 'sl' : targetHit ? 'target' : null,
  }
}

// `shown` (the app's Analyze/Live mode) re-loads the SL states when it changes,
// so the displayed SLs match the active trading mode. Desktop: a save and a
// removal name it too, and the server refuses them in the other mode, which
// `follow` then shows.
export function useTrailingSL(shown: AppMode, follow = followStoredMode) {
  const [slMap, setSlMap] = useState<Record<string, SLState>>({})
  // Desktop change (re-audit NEW-TR-07): a list that could not be read keeps
  // the stops last shown and is marked out of date, never shown as empty.
  const [slUnavailable, setSlUnavailable] = useState(false)

  // Desktop: the mode the page shows by the time an answer arrives. A stop of
  // the other one protects nothing on it.
  const shownRef = useRef(shown)
  useInsertionEffect(() => {
    shownRef.current = shown
  })

  const warnedRef = useRef(false)
  const requests = useRequestGeneration()
  // Load active SL states for display. Event-driven — refreshed when the
  // server-side risk monitor pushes a 'scalping_sl_update' (trail/clear) or on
  // any order event (e.g. the monitor's auto-exit). Desktop: also read again
  // every STOPS_READ_AGAIN_MS while there are stops.
  const loadStates = useCallback(() => {
    const token = requests.begin()
    scalpingApi
      .getSLStates()
      .then((resp) => {
        if (!requests.isCurrent(token)) return
        if (resp.status !== 'success' || !isBookOf(resp, shownRef.current)) {
          setSlUnavailable(true)
          return
        }
        const restored: Record<string, SLState> = {}
        for (const s of resp.data) {
          restored[slKey(s.symbol, s.exchange, s.product)] = fromBackend(s)
        }
        setSlMap(restored)
        setSlUnavailable(false)
      })
      .catch(() => {
        if (!requests.isCurrent(token)) return
        setSlUnavailable(true)
        if (!warnedRef.current) {
          warnedRef.current = true
          showToast.error('Failed to load active stop-losses — verify manually', 'orders')
        }
      })
  }, [requests])

  // Reload on mount and whenever the trading mode changes.
  // shown is a deliberate re-run trigger (not used inside the effect).
  // biome-ignore lint/correctness/useExhaustiveDependencies: shown is an intentional refresh trigger
  useEffect(() => {
    // Desktop: the other mode's stops go first. Kept while the read below
    // fails, a sandbox stop would show on a live position nothing protects.
    setSlMap({})
    loadStates()
  }, [loadStates, shown])

  const stops = Object.values(slMap)
  const hasStops = stops.length > 0
  const isAllKnown = stops.every((sl) => sl.watched !== undefined)
  useEffect(() => {
    if (!hasStops) return
    const wait = isAllKnown ? STOPS_READ_AGAIN_MS : STOPS_NOT_KNOWN_READ_AGAIN_MS
    const timer = setInterval(loadStates, wait)
    return () => clearInterval(timer)
  }, [hasStops, isAllKnown, loadStates])

  useOrderEventRefresh(loadStates, {
    events: ['scalping_sl_update', 'order_event', 'analyzer_update', 'close_position_event'],
    delay: 200,
  })

  // Desktop change (UI-02), to be offered upstream: a stop shows once the
  // server has saved it, and a save or a removal that fails says so. The web
  // showed the stop first and dropped the error, so a trader could watch a
  // stop that nothing enforced. The promise tells the dialog whether to close.
  const setSL = useCallback(
    async (sl: StopToSave): Promise<boolean> => {
      const mode = requestMode(shown)
      try {
        const resp = await scalpingApi.saveSL({ ...toBackend(sl), mode })
        if (resp.status !== 'success') throw new Error(resp.message)
        if (mode !== requestMode(shownRef.current)) return true
        const { data } = resp
        if (data) {
          const key = slKey(sl.symbol, sl.exchange, sl.product)
          setSlMap((prev) => ({ ...prev, [key]: fromBackend(data) }))
        } else {
          loadStates()
        }
        return true
      } catch (e) {
        const refused = modeRefusal(e, mode)
        const reason = refused
          ? refused.message + follow(refused.mode)
          : (stopRefusal(e) ?? SL_NOT_SAVED)
        showToast.error(reason, undefined, STAY)
        return false
      }
    },
    [loadStates, shown, follow]
  )

  const clearSL = useCallback(
    async (symbol: string, exchange: string, product: string): Promise<boolean> => {
      const mode = requestMode(shown)
      try {
        const resp = await scalpingApi.deleteSL(symbol, exchange, product, mode)
        if (resp.status !== 'success') throw new Error('not removed')
      } catch (e) {
        const refused = modeRefusal(e, mode)
        const reason = refused ? refused.message + follow(refused.mode) : SL_NOT_REMOVED
        showToast.error(reason, undefined, STAY)
        return false
      }
      const key = slKey(symbol, exchange, product)
      setSlMap((prev) => {
        const next = { ...prev }
        delete next[key]
        return next
      })
      // Read the stops back: the list is the server's, and one it still
      // enforces shows again.
      loadStates()
      return true
    },
    [loadStates, shown, follow]
  )

  return { slMap, slUnavailable, setSL, clearSL }
}
