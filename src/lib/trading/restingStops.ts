/**
 * Desktop: the stop orders a closed position leaves behind (#253).
 *
 * Closing a position sends its exit and nothing else, in Live and in the
 * sandbox alike, as on the web: a stop order still open on the symbol stays
 * there, and when it triggers with no position left it opens a new one the
 * other way. Nothing is cancelled here, because a trader may keep a stop as
 * an entry. Once a close was accepted, the order book is read and the trader
 * is told which stops are still open, in one message; a book that cannot be
 * read is said too, never passed over as "none".
 */

import { tradingApi } from '@/api/trading'
import { type DockOrder, parseOrder, statusTone } from '@/components/trading/dock/blotter'
import { useAuthStore } from '@/stores/authStore'
import { type AppMode, useThemeStore } from '@/stores/themeStore'
import type { ApiResponse } from '@/types/trading'
import { showToast } from '@/utils/toast'

/** Whether the position an order would act on was closed. */
export type OnClosed = (order: DockOrder) => boolean

interface Instrument {
  symbol: string
  exchange: string
}

/** How long the message stays: it names orders to look up, so longer than other toasts. */
const SHOWN_MS = 20_000
/** A book slower than this is told as not checked, so the trader is not left waiting. */
const BOOK_TIMEOUT_MS = 15_000
/** Orders named one by one; the rest are counted. */
const NAMED = 5

/**
 * A stop that can still trigger. A status this app does not know counts as
 * open: naming one order too many is a look at the order book, leaving one
 * out can be a position.
 */
function isRestingStop(order: DockOrder): boolean {
  const ended = ['done', 'failed', 'off'].includes(statusTone(order.order_status))
  return order.pricetype.startsWith('SL') && !ended
}

function inWords(order: DockOrder): string {
  const trigger = order.trigger_price > 0 ? `, trigger ${order.trigger_price}` : ''
  return `${order.action} ${order.quantity} ${order.product}${trigger}`
}

/** The order book as the server holds it now, refused if it is the other mode's. */
async function readOrders(mode: AppMode): Promise<DockOrder[]> {
  const apiKey = useAuthStore.getState().apiKey
  if (!apiKey) throw new Error('no API key')
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error('order book timed out')), BOOK_TIMEOUT_MS)
  })
  try {
    const book = await Promise.race([tradingApi.getOrders(apiKey), late])
    const orders = book.data?.orders
    if (book.status !== 'success' || !Array.isArray(orders)) throw new Error('no order book')
    // Sandbox answers carry mode "analyze", Live ones none. After a switch
    // between the close and this read, the book says nothing about the close.
    const sandbox = (book as { mode?: string }).mode === 'analyze'
    if (sandbox !== (mode === 'analyzer')) throw new Error('order book of the other mode')
    return orders.map(parseOrder)
  } finally {
    clearTimeout(timer)
  }
}

/**
 * Tell the trader which stop orders are still open where a position was just
 * closed. `mode` is the mode the close was sent in. Never throws, and says
 * nothing when no stop is left.
 */
export async function tellRestingStops(onClosed: OnClosed, mode: AppMode): Promise<void> {
  let stops: DockOrder[]
  try {
    stops = (await readOrders(mode)).filter((o) => isRestingStop(o) && onClosed(o))
  } catch {
    showToast.warning('Open stop orders could not be checked.', undefined, {
      duration: SHOWN_MS,
      description:
        'A stop left open after its position is closed can open a new position. Look at the order book.',
    })
    return
  }
  if (stops.length === 0) return
  if (stops.length === 1) {
    const [stop] = stops
    showToast.warning(`A stop order is still open on ${stop.symbol}.`, undefined, {
      duration: SHOWN_MS,
      description: `${inWords(stop)}. If it triggers while you hold no position, it opens a new one. Cancel it in the order book if you do not want that.`,
    })
    return
  }
  const named = stops.slice(0, NAMED).map((o) => `${o.symbol} ${inWords(o)}`)
  const more = stops.length > NAMED ? `; and ${stops.length - NAMED} more` : ''
  showToast.warning(`${stops.length} stop orders are still open.`, undefined, {
    duration: SHOWN_MS,
    description: `${named.join('; ')}${more}. If one triggers while you hold no position in it, it opens a new one. Cancel those you do not want in the order book.`,
  })
}

/** The orders on one instrument, whatever their product. */
export function onInstrument(closed: Instrument): OnClosed {
  return (order) => order.symbol === closed.symbol && order.exchange === closed.exchange
}

/** Square off one position, then tell of the stops left on its symbol. */
export async function closePositionAndTell(
  position: Instrument & { product: string }
): Promise<ApiResponse<void>> {
  const mode = useThemeStore.getState().appMode
  const { symbol, exchange, product } = position
  const answer = await tradingApi.closePosition(symbol, exchange, product)
  if (answer.status === 'success') void tellRestingStops(onInstrument(position), mode)
  return answer
}

/**
 * Square off every position, then tell once of every stop left: with no
 * position open there is nothing for any of them to protect. When only some
 * could be closed, the server's error names each one still open as
 * "SYMBOL (EXCHANGE): reason", and their stops are left out.
 */
export async function closeAllPositionsAndTell(): Promise<ApiResponse<void>> {
  const mode = useThemeStore.getState().appMode
  try {
    const answer = await tradingApi.closeAllPositions()
    if (answer.status === 'success') void tellRestingStops(() => true, mode)
    return answer
  } catch (e) {
    const failed = (e as { response?: { data?: { message?: unknown } } }).response?.data?.message
    if (typeof failed === 'string' && failed.includes('could not be squared off')) {
      void tellRestingStops((o) => !failed.includes(` ${o.symbol} (${o.exchange}):`), mode)
    }
    throw e
  }
}
