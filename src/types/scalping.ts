// Types for the /scalping keyboard-driven options scalping terminal.
// Order constants mirror OpenAlgo (docs/prompt/order-constants.md).
import type { Position } from './trading'

export type OptionType = 'CE' | 'PE'
export type ScalpingProduct = 'MIS' | 'NRML' | 'CNC'
export type ScalpingAction = 'BUY' | 'SELL'
export type Segment = 'OPTIONS' | 'FUTURES' | 'EQUITY'
/** Desktop: the mode a request is for, in the server's words. */
export type ScalpingMode = 'live' | 'analyze'

// A single tradable instrument (equity share or futures contract) from search.
export interface SearchInstrument {
  symbol: string
  exchange: string
  lotsize: number
  name?: string
}

export interface ScalpingUnderlying {
  underlying: string
  index_exchange: string // NSE_INDEX | BSE_INDEX
  fo_exchange: string // NFO | BFO
}

export interface UnderlyingsResponse {
  status: string
  data: ScalpingUnderlying[]
}

export interface ExpiryResponse {
  status: string
  data: string[] // DDMMMYY, e.g. "28OCT25"
  message?: string
}

export interface OptionLeg {
  symbol: string
  label: string // ATM, ITM1, OTM2, ...
  ltp?: number
  bid?: number
  ask?: number
  lotsize?: number | null
  tick_size?: number | null
  exists?: boolean
}

export interface OptionChainRow {
  strike: number
  ce: OptionLeg
  pe: OptionLeg
}

export interface OptionChainResponse {
  status: string
  underlying: string
  underlying_ltp?: number
  expiry_date: string
  atm_strike?: number
  chain: OptionChainRow[]
  fo_exchange: string
  index_exchange?: string
  underlying_symbol?: string | null
  underlying_exchange?: string | null
  message?: string
}

// A selected leg ready for subscription/trading.
export interface SelectedLeg {
  symbol: string
  exchange: string // fo_exchange (NFO | BFO)
  optionType: OptionType
  strike: number
  lotsize: number
  tickSize: number
}

export interface ScalpingOrderRequest {
  symbol: string
  exchange: string // NFO | BFO
  action: ScalpingAction
  quantity: number
  product: ScalpingProduct
  lots?: number // sent on manual entry so the lot cap is enforced server-side
  ltp?: number // live WS LTP; used as a prefetched quote so sandbox skips its quote fetch
  mode?: ScalpingMode // desktop: the mode the page shows; nothing is sent in the other one
  predefined?: PredefinedLevels // desktop, order only: OpenAlgo sets the stop, not the page
}

export type PredefinedUnit = 'PTS' | 'PCT'

/** A distance from the price, as the trader entered it. */
export interface PredefinedLevel {
  value: number
  unit: PredefinedUnit
}

/** Desktop: the predefined stop-loss and target of an order. */
export interface PredefinedLevels {
  sl?: PredefinedLevel
  target?: PredefinedLevel
  price?: number // what they are measured from; OpenAlgo asks for it when missing
}

export interface ScalpingOrderResponse {
  status: string
  orderid?: string
  message?: string
  // close_all only: what happened to each position of the scalping list.
  results?: { symbol: string; status: 'success' | 'error' }[]
  // Desktop: no order event tells of this answer, so the page has to.
  unannounced?: boolean
}

// Stop-loss / trailing-SL state persisted per (symbol, exchange, product) leg.
export interface ScalpingSLState {
  symbol: string
  exchange: string
  product: ScalpingProduct
  mode?: string // 'analyze' (sandbox) | 'live' — server-stamped; segregates SLs
  side: ScalpingAction
  entry_price: number
  quantity: number
  initial_sl: number | null
  trailing_enabled: boolean
  trailing_step: number | null
  highest_price: number | null
  lowest_price: number | null
  current_sl: number | null
  target: number | null
  is_active: boolean
  // Desktop: whether prices reach this stop. Null or missing is not known.
  watched?: boolean | null
  // Desktop: the order that may still close the position, so that this stop
  // sends nothing meanwhile. Null or missing while there is none.
  waits_for?: string | null
  // An exit of this stop that has not got through, and what to do about it.
  // Null or missing while there is none.
  exit_state?: StopExitState | null
  exit_message?: string | null
}

type PositionFigure = 'quantity' | 'average_price' | 'ltp' | 'pnl'

/** Desktop: a position whose figures are numbers. One that is not known is undefined. */
export type ScalpingPosition = Omit<Position, PositionFigure> &
  Partial<Pick<Position, PositionFigure>>

/** What a stop that was hit could not finish. */
export type StopExitState = 'retrying' | 'needs_you' | 'needs_you_retrying'

/** Desktop: why the stop on a row does not protect its position, or not yet. */
export type StopIssue =
  | 'nothing_set'
  | 'not_known'
  | 'not_watched'
  | 'on_hold'
  | 'wrong_side'
  | StopExitState

export interface SLStatesResponse {
  status: string
  data: ScalpingSLState[]
  mode?: ScalpingMode // desktop: the mode the stops are for
}

// Derived per-(symbol, exchange, product) row for the position book.
// Combines the current open position, today's buy/sell trades, realized +
// unrealized P&L, and the active SL. Rows with netQty 0 still appear if there
// were trades today (realized P&L must stay visible until session reset).
export interface ScalpingPositionRow {
  symbol: string
  exchange: string
  product: ScalpingProduct
  side: 'BUY' | 'SELL' | '-'
  netQty: number
  ltp: number | null // null = no price known
  sl: number | null
  target: number | null // take-profit price (null = none)
  trailingStep: number | null // trailing step when TSL enabled (null = off)
  stopIssue: StopIssue | null
  stopAlso: StopIssue | null // that nothing is set or no price reaches it, beside another issue
  stopWaitsFor?: string // the order a stop that is on hold waits for
  stopExitMessage?: string // what an exit that has not got through says
  realizedPnl: number | null // null = today's trades are not read, as for buy and sell below
  unrealizedPnl: number | null // null = the LTP or the average is not known
  totalPnl: number | null
  avgPrice: number | null
  buyQty: number | null
  buyAvg: number | null
  sellQty: number | null
  sellAvg: number | null
}
