/**
 * Desktop: the stop orders a closed position leaves behind (#253).
 *
 * Closing a position sends its exit and nothing else, in Live and in the
 * sandbox alike, as on the web: a stop order still open on the symbol stays
 * there, and when it triggers with no position left it opens a new one the
 * other way. Nothing is cancelled here, because a trader may keep a stop as
 * an entry. Once a close was accepted, the order book is read and the trader
 * is told which stops are still open on what was closed, in one message; a
 * book that cannot be read is said too, never passed over as "none". Closing
 * half of a position from the chart tells of the stops larger than the rest.
 */

import { tradingApi } from '@/api/trading'
import {
  type DockOrder,
  num,
  parseOrder,
  parsePosition,
  positionKey,
  statusTone,
} from '@/components/trading/dock/blotter'
import { positionProduct } from '@/lib/positionProduct'
import { readServerMode } from '@/lib/serverMode'
import { bookOf } from '@/lib/trading/bookMode'
import { useAuthStore } from '@/stores/authStore'
import { type AppMode, useThemeStore } from '@/stores/themeStore'
import type { ApiResponse, BookMode } from '@/types/trading'
import { showToast } from '@/utils/toast'

/** Whether the position an order would act on was closed. */
export type OnClosed = (order: DockOrder) => boolean

interface Instrument {
  symbol: string
  exchange: string
}

interface HeldPosition extends Instrument {
  product: string
  quantity: number
}

/** How long the message stays: it names orders to look up, so longer than other toasts. */
const SHOWN_MS = 20_000
/** Books slower than this are told as not checked, so the trader is not left waiting. */
const BOOK_TIMEOUT_MS = 15_000
/** Orders named one by one; the rest are counted. */
const NAMED = 5
/**
 * How the status of a finished order starts where a broker adds to it, such as
 * "cancelled amo". "cancel pending" and "cancellation requested" are not finished.
 */
const ENDED = /^(cancell?ed|rejected|expired|complete|executed)/

/**
 * A stop that can still trigger. A status this app does not know counts as
 * open: naming one order too many is a look at the order book, leaving one
 * out can be a position.
 */
function isRestingStop(order: DockOrder): boolean {
  const status = order.order_status
  const ended = ['done', 'failed', 'off'].includes(statusTone(status)) || ENDED.test(status)
  return order.pricetype.startsWith('SL') && !ended
}

/** A delivery sale opens no position the other way: it sells what the trader owns. */
const sellsHoldings = (order: DockOrder) =>
  positionProduct(order.exchange, order.product) === 'CNC' && order.action === 'SELL'

const nameOf = (on: Instrument) => `${on.symbol} (${on.exchange})`

/** The stops one by one, by symbol where there are several; past five they are counted. */
function inWords(stops: DockOrder[]): string {
  const named = stops.slice(0, NAMED).map((o) => {
    const on = stops.length > 1 ? `${nameOf(o)} ` : ''
    const trigger = o.trigger_price > 0 ? `, trigger ${o.trigger_price}` : ''
    return `${on}${o.action} ${o.quantity} ${o.product}${trigger}`
  })
  const more = stops.length > NAMED ? `; and ${stops.length - NAMED} more` : ''
  return `${named.join('; ')}${more}.`
}

/** What the stops do when they trigger with their position closed. */
function whatTheyDo(stops: DockOrder[]): string {
  const several = stops.length > 1
  const delivery = stops.filter(sellsHoldings).length
  if (delivery === stops.length) {
    return `If ${several ? 'one' : 'it'} triggers, it sells from your holdings, if you have any.`
  }
  const opens = several
    ? 'If one triggers while you hold no position in it, it opens a new one'
    : 'If it triggers while you hold no position, it opens a new one'
  return delivery > 0
    ? `${opens}; a CNC SELL sells from your holdings instead, if you have any.`
    : `${opens}.`
}

/** A book's rows, refused when it could not be read or is the other mode's. */
function rowsOf<T>(answer: ApiResponse<unknown>, rows: T[] | undefined, mode: AppMode): T[] {
  if (answer.status !== 'success' || !Array.isArray(rows)) throw new Error('no book')
  // After a switch between the close and this read, the book says nothing
  // about the close.
  bookOf(answer, mode)
  return rows
}

interface OpenNow {
  stops: DockOrder[]
  /**
   * The quantity the sandbox still holds, by position. A close there fills
   * before it is answered, or waits for a price with the answer still
   * "success", so what is in its position book was not closed. Empty in Live:
   * a broker's position book can be behind the fill.
   */
  held: Map<string, number>
}

async function readOpen(mode: AppMode): Promise<OpenNow> {
  const apiKey = useAuthStore.getState().apiKey
  if (!apiKey) throw new Error('no API key')
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error('books timed out')), BOOK_TIMEOUT_MS)
  })
  try {
    const books = Promise.all([
      tradingApi.getOrders(apiKey),
      mode === 'analyzer' ? tradingApi.getPositions(apiKey) : null,
    ])
    const [orders, positions] = await Promise.race([books, late])
    const rows = positions ? rowsOf(positions, positions.data, mode).map(parsePosition) : []
    return {
      stops: rowsOf(orders, orders.data?.orders, mode).map(parseOrder).filter(isRestingStop),
      held: new Map(rows.map((p) => [positionKey(p), Math.abs(p.quantity)])),
    }
  } finally {
    clearTimeout(timer)
  }
}

function warn(title: string, description: string): void {
  showToast.warning(title, undefined, { duration: SHOWN_MS, description })
}

function warnUnchecked(): void {
  warn(
    'Open stop orders could not be checked.',
    'A stop left open after its position is closed can open a new position. Look at the order book.'
  )
}

/**
 * The mode a close is carried out in, for `tellRestingStops`: call it as the
 * close is sent. Another program can switch the mode while the page is open,
 * so the server is asked, and the page's copy stands only without an answer.
 */
async function closeMode(meant?: BookMode): Promise<AppMode> {
  // A close that names its mode is refused in the other one.
  if (meant) return meant === 'live' ? 'live' : 'analyzer'
  const shown = useThemeStore.getState().appMode
  return (await readServerMode()) ?? shown
}

/**
 * Tell the trader which stop orders are still open where a position was just
 * closed. `mode` is the mode the close was carried out in. Never throws, and
 * says nothing when no stop is left.
 */
export async function tellRestingStops(
  onClosed: OnClosed,
  mode: AppMode | Promise<AppMode>
): Promise<void> {
  let stops: DockOrder[]
  try {
    const open = await readOpen(await mode)
    stops = open.stops.filter((o) => onClosed(o) && !open.held.get(positionKey(o)))
  } catch {
    warnUnchecked()
    return
  }
  if (stops.length === 0) return
  const one = stops.length === 1
  warn(
    one
      ? `A stop order is still open on ${nameOf(stops[0])}.`
      : `${stops.length} stop orders are still open.`,
    `${inWords(stops)} ${whatTheyDo(stops)} ${
      one
        ? 'Cancel it in the order book if you do not want that.'
        : 'Cancel those you do not want in the order book.'
    }`
  )
}

/** The orders on one instrument, whatever their product. */
export function onInstrument(closed: Instrument): OnClosed {
  return (order) => order.symbol === closed.symbol && order.exchange === closed.exchange
}

/**
 * The orders on what scalping's Close All closed. Its answer names symbols
 * without an exchange, which `open`, the page's open scalping positions, adds.
 * A symbol the page does not hold is taken on any exchange.
 */
export function onSymbols(closed: readonly string[], open: readonly Instrument[]): OnClosed {
  return (order) => {
    const rows = open.filter((p) => p.symbol === order.symbol)
    const here = rows.length === 0 || rows.some((p) => p.exchange === order.exchange)
    return closed.includes(order.symbol) && here
  }
}

/**
 * Tell of the stops that are larger than what closing `closed` of `position`
 * left: when such an order triggers, the rest of it opens a position the other
 * way. `position` is as it was before the close.
 */
export async function tellOversizedStops(
  position: HeldPosition,
  closed: number,
  mode: AppMode
): Promise<void> {
  const key = positionKey(position)
  const exit = position.quantity > 0 ? 'SELL' : 'BUY'
  let stops: DockOrder[]
  let left: number
  try {
    const open = await readOpen(mode)
    stops = open.stops.filter((o) => positionKey(o) === key && o.action === exit)
    left = open.held.get(key) ?? Math.abs(position.quantity) - closed
  } catch {
    warnUnchecked()
    return
  }
  if (stops.reduce((sum, o) => sum + o.quantity, 0) <= left) return
  const rest = stops.every(sellsHoldings)
    ? 'sells from your holdings, if you have any'
    : 'opens a new position the other way'
  warn(
    stops.length === 1
      ? `The stop order on ${nameOf(position)} is larger than your position now.`
      : `The stop orders on ${nameOf(position)} are larger than your position now.`,
    `${inWords(stops)} ${left} stay open. What is above that ${rest} when it triggers. Lower the quantity or cancel it in the order book.`
  )
}

/**
 * Square off one position, then tell of the stops left on its symbol. `meant`
 * is the mode of the position on screen: in the other one nothing is closed.
 */
export async function closePositionAndTell(
  position: Instrument & { product: string },
  meant?: BookMode
): Promise<ApiResponse<void>> {
  const mode = closeMode(meant)
  const { symbol, exchange, product } = position
  const answer = await tradingApi.closePosition(symbol, exchange, product, meant)
  if (answer.status === 'success') void tellRestingStops(onInstrument(position), mode)
  return answer
}

/** The words of a Close All's error with the exchange behind each, if one is given: "SBIN (NSE)". */
const WORDS = /([^\s:,()]*[^\s:,().])(?: \((\w+)\))?/g

/** Whether the error of a Close All names the position on `symbol`. */
function isNamed(error: string, { symbol, exchange }: Instrument): boolean {
  return [...error.matchAll(WORDS)].some(
    ([, word, on]) => word === symbol && (on === undefined || on === exchange)
  )
}

/**
 * Square off every position, then tell once of the stops left on what was
 * open: `rows` is the position book as the page has it. A stop on any other
 * symbol was there without a position, so the close did not change what it
 * does. When only some could be closed, Live's error names each one that may
 * still be open, and their stops are left out. An error that names none, and
 * no exchange that was not read, is of a close that sent nothing. The sandbox
 * says so in its position book. `meant` as in `closePositionAndTell`.
 */
export async function closeAllPositionsAndTell(
  rows: readonly HeldPosition[],
  meant?: BookMode
): Promise<ApiResponse<void>> {
  const mode = closeMode(meant)
  const open = rows.filter((p) => num(p.quantity) !== 0).map(onInstrument)
  const onClosed: OnClosed = (order) => open.some((isOn) => isOn(order))
  try {
    const answer = await tradingApi.closeAllPositions(meant)
    if (answer.status === 'success') void tellRestingStops(onClosed, mode)
    return answer
  } catch (e) {
    const failed = (e as { response?: { data?: { message?: unknown } } }).response?.data?.message
    if (typeof failed === 'string') {
      const said = ['could not be squared off', 'did not return all positions']
      const isInPart = rows.some((p) => isNamed(failed, p)) || said.some((s) => failed.includes(s))
      if (isInPart) void tellRestingStops((o) => onClosed(o) && !isNamed(failed, o), mode)
    }
    throw e
  }
}
