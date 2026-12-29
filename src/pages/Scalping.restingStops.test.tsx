/**
 * Desktop (#253): F6, Close All and a position's Close on the scalping terminal
 * tell of the stop orders still open on what they closed.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, userEvent, waitFor } from '@/test/test-utils'
import Scalping from './Scalping'

const { scalping, warning, ok, HELD, stop } = vi.hoisted(() => {
  const HELD = {
    symbol: 'SBIN',
    exchange: 'NSE',
    product: 'MIS',
    quantity: 100,
    average_price: 800,
    ltp: 801,
    pnl: 100,
  }
  return {
    HELD,
    scalping: { closeAll: vi.fn(), closeLeg: vi.fn() },
    warning: vi.fn(),
    ok: (data: unknown) => async () => ({ status: 'success', data }),
    stop: (symbol: string, exchange = 'NSE') => ({
      ...HELD,
      symbol,
      exchange,
      orderid: symbol,
      action: 'SELL',
      pricetype: 'SL-M',
      trigger_price: 795,
      order_status: 'trigger pending',
      timestamp: '',
    }),
  }
})

vi.mock('@/api/scalping', () => ({
  scalpingApi: {
    getAllUnderlyings: ok([]),
    getExpiry: ok([]),
    getStrikes: ok([]),
    futures: ok([]),
    search: ok([]),
    getTracked: ok([HELD]),
    getSLStates: ok([]),
    ...scalping,
  },
}))
vi.mock('@/api/trading', () => ({
  tradingApi: {
    getPositions: ok([HELD]),
    getOrders: ok({ orders: [stop('SBIN'), stop('SBIN', 'BSE'), stop('INFY')] }),
    getTrades: ok([]),
    getMultiQuotes: ok([]),
  },
}))
vi.mock('@/hooks/useMarketData', () => ({
  useMarketData: () => ({
    data: new Map(),
    isConnected: true,
    isAuthenticated: true,
    isFallbackMode: false,
  }),
}))
vi.mock('@/hooks/useOrderEventRefresh', () => ({ useOrderEventRefresh: () => {} }))
vi.mock('@/components/scalping/ScalpChart', () => ({ ScalpChart: () => null }))
vi.mock('@/utils/toast', () => ({
  showToast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning },
}))
vi.mock('@/stores/authStore', () => {
  const state = { apiKey: 'test-key' }
  const useAuthStore = (select: (s: typeof state) => unknown) => select(state)
  return { useAuthStore: Object.assign(useAuthStore, { getState: () => state }) }
})
vi.mock('@/stores/themeStore', () => {
  const state = { appMode: 'live' }
  const useThemeStore = (select: (s: typeof state) => unknown) => select(state)
  return {
    useThemeStore: Object.assign(useThemeStore, { getState: () => state }),
    onModeChange: () => () => {},
  }
})

beforeEach(() => {
  vi.clearAllMocks()
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Scalping />
    </QueryClientProvider>
  )
})

const TOLD = 'A stop order is still open on SBIN (NSE).'

it('F6 tells of the stops on what it closed, and of no other symbol or exchange', async () => {
  scalping.closeAll.mockResolvedValue({
    status: 'success',
    results: [
      { symbol: 'SBIN', status: 'success' },
      { symbol: 'INFY', status: 'error' },
    ],
  })
  // Its books are on screen: the answer to F6 names no exchange, they do.
  await screen.findByRole('button', { name: 'Close' })
  fireEvent.keyDown(document.body, { key: 'F6' })
  await waitFor(() => expect(warning).toHaveBeenCalledTimes(1))
  expect(warning.mock.calls[0][0]).toBe(TOLD)
})

it('F6 with nothing to close says nothing', async () => {
  scalping.closeAll.mockResolvedValue({ status: 'success', results: [] })
  fireEvent.keyDown(document.body, { key: 'F6' })
  await waitFor(() => expect(scalping.closeAll).toHaveBeenCalledTimes(1))
  await new Promise((resolve) => setTimeout(resolve, 20))
  expect(warning).not.toHaveBeenCalled()
})

it("a position's Close tells of the stops on its symbol", async () => {
  scalping.closeLeg.mockResolvedValue({ status: 'success' })
  await userEvent.click(await screen.findByRole('button', { name: 'Close' }))
  await waitFor(() => expect(warning).toHaveBeenCalledTimes(1))
  expect(warning.mock.calls[0][0]).toBe(TOLD)
})
