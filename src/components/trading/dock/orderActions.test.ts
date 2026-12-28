import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { DockOrder, DockPosition } from './blotter'
import {
  cancelDockOrder,
  closeAllDockPositions,
  closeDockPosition,
  type OrderActionContext,
} from './orderActions'

const fake = vi.hoisted(() => ({
  api: {
    cancelOrder: vi.fn(),
    closePosition: vi.fn(),
    closeAllPositions: vi.fn(),
    getOrders: vi.fn(),
  },
  toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() },
  plain: { warning: vi.fn() },
}))
vi.mock('@/api/trading', () => ({ tradingApi: fake.api }))
vi.mock('@/utils/toast', () => ({ showToast: fake.toast, toast: fake.plain }))
vi.mock('@/stores/authStore', () => ({
  useAuthStore: { getState: () => ({ apiKey: 'test-key' }) },
}))

const order = { orderid: '42', symbol: 'SBIN', exchange: 'NSE' } as DockOrder
const position = { symbol: 'SBIN', exchange: 'NSE', product: 'MIS', quantity: 10 } as DockPosition
const ctx = (over: Partial<OrderActionContext> = {}): OrderActionContext => ({
  appMode: 'live',
  refuse: vi.fn(() => false),
  refresh: vi.fn(),
  ...over,
})

beforeEach(() => {
  vi.clearAllMocks()
  fake.api.cancelOrder.mockResolvedValue({ status: 'success' })
  fake.api.closePosition.mockResolvedValue({ status: 'success' })
  fake.api.closeAllPositions.mockResolvedValue({ status: 'success' })
  fake.api.getOrders.mockResolvedValue({ status: 'success', data: { orders: [] } })
})

describe('the dock order actions', () => {
  it('cancel sends the order id and reports success', async () => {
    const c = ctx()
    expect(await cancelDockOrder(order, c)).toBe(true)
    expect(fake.api.cancelOrder).toHaveBeenCalledWith('42')
    expect(c.refresh).toHaveBeenCalled()
  })

  it('close sends symbol, exchange and product to the square-off route', async () => {
    expect(await closeDockPosition(position, ctx())).toBe(true)
    expect(fake.api.closePosition).toHaveBeenCalledWith('SBIN', 'NSE', 'MIS', 'live')
  })

  // Desktop. The analyzer's own message is left out for a close the server never looked at.
  it.each(['live', 'analyzer'] as const)(
    'a close refused for the other mode is no close, and is told in %s',
    async (appMode) => {
      const now = appMode === 'live' ? 'sandbox' : 'live'
      const data = {
        status: 'error',
        code: 'mode_changed',
        mode: now,
        message: 'Nothing was closed.',
      }
      fake.api.closePosition.mockRejectedValue({ response: { status: 409, data } })
      const c = ctx({ appMode })
      expect(await closeDockPosition(position, c)).toBe(false)
      expect(fake.plain.warning.mock.calls).toEqual([['Nothing was closed.']])
      expect(fake.toast.error).not.toHaveBeenCalled()
      expect(c.refresh).toHaveBeenCalled()
    }
  )

  it('sends nothing while trading is locked', async () => {
    const c = ctx({ refuse: vi.fn(() => true) })
    expect(await cancelDockOrder(order, c)).toBe(false)
    expect(await closeDockPosition(position, c)).toBe(false)
    expect(fake.api.cancelOrder).not.toHaveBeenCalled()
    expect(fake.api.closePosition).not.toHaveBeenCalled()
  })

  it('leaves analyzer outcomes to the global analyzer toast', async () => {
    fake.api.closePosition.mockResolvedValue({ status: 'error', message: 'No position' })
    expect(await closeDockPosition(position, ctx({ appMode: 'analyzer' }))).toBe(false)
    expect(fake.toast.error).not.toHaveBeenCalled()
    expect(await closeDockPosition(position, ctx({ appMode: 'live' }))).toBe(false)
    expect(fake.toast.error).toHaveBeenCalledWith('No position', 'orders')
  })

  // The dock's Close and the chart menu's Close and Reverse are this function.
  it('close and close all tell of a stop order left on the symbol', async () => {
    const stop = { ...order, pricetype: 'SL-M', order_status: 'trigger pending' }
    fake.api.getOrders.mockResolvedValue({ status: 'success', data: { orders: [stop] } })
    await closeDockPosition(position, ctx())
    await vi.waitFor(() => expect(fake.toast.warning).toHaveBeenCalledTimes(1))
    expect(fake.toast.warning.mock.calls[0][0]).toBe('A stop order is still open on SBIN (NSE).')
    await closeAllDockPositions([position], ctx())
    await vi.waitFor(() => expect(fake.toast.warning).toHaveBeenCalledTimes(2))
    expect(fake.api.cancelOrder).not.toHaveBeenCalled()
  })
})
