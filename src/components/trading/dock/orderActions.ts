/**
 * The dock's order actions, as plain functions: cancel one order, close one
 * position, cancel every order, close every position.
 *
 * They lived inside the dock component. The chart's right-click menu offers
 * the same cancel and close for the symbol on the chart, and it must not grow
 * a second order path beside this one, so both call these. Each goes through
 * the session web routes the dock always used, which read the platform's
 * analyzer switch on the server: in analyzer mode the order goes to the
 * sandbox, in live mode to the broker, and nothing here decides which.
 * Desktop: a close names the mode the dock shows, and the server closes
 * nothing when it is in the other one by now.
 *
 * Toasts follow the scalping terminal's split. In analyzer mode the
 * analyzer_update event toasts every outcome globally, so these only speak
 * when that handler will not: live mode, or a transport error.
 *
 * A close that was accepted also tells of the stop orders still open on the
 * symbol, in both modes (desktop, lib/trading/restingStops).
 */

import { tradingApi } from '@/api/trading'
import { toldOfOtherMode } from '@/lib/trading/closeFailure'
import { closeAllPositionsAndTell, closePositionAndTell } from '@/lib/trading/restingStops'
import type { AppMode } from '@/stores/themeStore'
import type { BookMode } from '@/types/trading'
import { showToast } from '@/utils/toast'
import type { DockOrder, DockPosition } from './blotter'

export interface OrderActionContext {
  appMode: AppMode
  /**
   * True when trading is locked (a replay on screen, a workspace switching),
   * having already told the trader why. Asked first, every time.
   */
  refuse(): boolean
  /** Refetch the books once the action has been sent. */
  refresh(): void
}

/**
 * The trader-facing reason out of an API error, falling back to the
 * transport's message.
 */
export function apiErrorMessage(e: unknown): string {
  const err = e as { response?: { data?: { message?: string } }; message?: string }
  return err.response?.data?.message || err.message || 'Request failed'
}

/** Whether the analyzer_update handler already toasts this failure. */
function handledGlobally(ctx: OrderActionContext, e: unknown): boolean {
  return ctx.appMode === 'analyzer' && !!(e as { response?: unknown }).response
}

/** The mode the dock shows, as a close names it. */
function shownMode(ctx: OrderActionContext): BookMode {
  return ctx.appMode === 'live' ? 'live' : 'sandbox'
}

/**
 * Say why a close failed. One refused for the other mode reached neither the
 * broker nor the sandbox, so no analyzer_update toasts it.
 */
function tellCloseFailed(ctx: OrderActionContext, e: unknown): void {
  if (toldOfOtherMode(e, 'OpenAlgo changed its mode. Nothing was closed.')) return
  if (!handledGlobally(ctx, e)) showToast.error(apiErrorMessage(e), 'orders')
}

/** Cancel one working order. True when the server accepted the cancel. */
export async function cancelDockOrder(order: DockOrder, ctx: OrderActionContext): Promise<boolean> {
  if (ctx.refuse()) return false
  let ok = false
  try {
    const res = await tradingApi.cancelOrder(order.orderid)
    ok = res.status === 'success'
    if (ok) {
      // cancel_order_event only plays the sound in live mode.
      if (ctx.appMode === 'live') showToast.success(`Order cancelled: ${order.orderid}`, 'orders')
    } else if (ctx.appMode === 'live') {
      showToast.error(res.message || 'Cancel failed', 'orders')
    }
  } catch (e) {
    if (!handledGlobally(ctx, e)) showToast.error(apiErrorMessage(e), 'orders')
  }
  ctx.refresh()
  return ok
}

/**
 * Square off one position through the per-position web route. Success is
 * toasted by the close_position_event it raises, in both modes. True when
 * the server accepted the square-off.
 */
export async function closeDockPosition(
  p: DockPosition,
  ctx: OrderActionContext
): Promise<boolean> {
  if (ctx.refuse()) return false
  let ok = false
  try {
    const res = await closePositionAndTell(p, shownMode(ctx))
    ok = res.status === 'success'
    if (!ok && ctx.appMode === 'live') {
      showToast.error(res.message || 'Close failed', 'orders')
    }
  } catch (e) {
    tellCloseFailed(ctx, e)
  }
  ctx.refresh()
  return ok
}

export async function cancelAllDockOrders(ctx: OrderActionContext): Promise<void> {
  if (ctx.refuse()) return
  try {
    const res = await tradingApi.cancelAllOrders()
    if (res.status !== 'success' && ctx.appMode === 'live') {
      showToast.error(res.message || 'Cancel all failed', 'orders')
    }
  } catch (e) {
    if (!handledGlobally(ctx, e)) showToast.error(apiErrorMessage(e), 'orders')
  }
  ctx.refresh()
}

/** Square off every position; `positions` is the book as the dock shows it. */
export async function closeAllDockPositions(
  positions: readonly DockPosition[],
  ctx: OrderActionContext
): Promise<void> {
  if (ctx.refuse()) return
  try {
    const res = await closeAllPositionsAndTell(positions, shownMode(ctx))
    if (res.status !== 'success' && ctx.appMode === 'live') {
      showToast.error(res.message || 'Close all failed', 'orders')
    }
  } catch (e) {
    tellCloseFailed(ctx, e)
  }
  ctx.refresh()
}
