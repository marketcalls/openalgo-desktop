/**
 * Desktop: in Analyzer mode the terminal leaves an order's message to the event
 * of that order. An answer no order announced (`unannounced`) is said by the
 * page, or the trader sees no order and no reason.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import Scalping from './Scalping'

const { CE, scalping, error, ok } = vi.hoisted(() => ({
  CE: 'NIFTY28OCT2625000CE',
  scalping: { placeOrder: vi.fn(), closeLeg: vi.fn(), closeAll: vi.fn(), cancelAll: vi.fn() },
  error: vi.fn(),
  ok: (data: unknown) => async () => ({ status: 'success', data, mode: 'analyze' }),
}))

vi.mock('@/api/scalping', () => {
  const leg = (symbol: string) => ({ symbol, lotsize: 75, tick_size: 0.05, exists: true })
  return {
    scalpingApi: {
      getAllUnderlyings: ok(['NIFTY']),
      getExpiry: ok(['28-OCT-26']),
      getStrikes: async () => ({
        status: 'success',
        underlying: 'NIFTY',
        expiry_date: '28-OCT-26',
        atm_strike: 25000,
        chain: [{ strike: 25000, ce: leg(CE), pe: leg('NIFTY28OCT2625000PE') }],
        fo_exchange: 'NFO',
        underlying_symbol: 'NIFTY',
        underlying_exchange: 'NSE_INDEX',
      }),
      futures: ok([]),
      search: ok([]),
      getTracked: ok([{ symbol: CE, exchange: 'NFO', product: 'MIS' }]),
      getSLStates: ok([]),
      ...scalping,
    },
  }
})
vi.mock('@/api/trading', () => ({
  tradingApi: {
    getPositions: ok([
      {
        symbol: CE,
        exchange: 'NFO',
        product: 'MIS',
        quantity: 75,
        average_price: 100,
        ltp: 101,
        pnl: 75,
      },
    ]),
    getOrders: ok({ orders: [] }),
    getTrades: ok([]),
    getMultiQuotes: async () => ({ status: 'success', results: [] }),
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
  showToast: { success: vi.fn(), error, info: vi.fn(), warning: vi.fn() },
}))
vi.mock('@/stores/authStore', () => {
  const state = { apiKey: 'test-key' }
  const useAuthStore = (select: (s: typeof state) => unknown) => select(state)
  return { useAuthStore: Object.assign(useAuthStore, { getState: () => state }) }
})
vi.mock('@/stores/themeStore', () => {
  const state = { appMode: 'analyzer' }
  const useThemeStore = (select: (s: typeof state) => unknown) => select(state)
  return {
    useThemeStore: Object.assign(useThemeStore, { getState: () => state }),
    onModeChange: () => () => {},
  }
})

const WHY = 'Nothing was sent. An earlier stop-loss is still active for this contract.'
const refused = (status: number, body: object) => ({ response: { status, data: body } })
const answer = (extra: object = {}) => ({ status: 'error', message: WHY, ...extra })

beforeEach(async () => {
  vi.clearAllMocks()
  localStorage.setItem('scalping.armed', '1')
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Scalping />
    </QueryClientProvider>
  )
  await waitFor(() =>
    expect(screen.getByRole('combobox', { name: 'Call Strike' })).toHaveTextContent('25000')
  )
  await screen.findByRole('button', { name: 'Close' })
})
afterEach(() => localStorage.clear())

const actions = [
  { name: 'an entry', button: /Buy Call/, request: scalping.placeOrder },
  { name: 'a Close', button: 'Close', request: scalping.closeLeg },
  { name: 'Close All', button: /Close All/, request: scalping.closeAll },
  { name: 'Cancel All', button: /Cancel All/, request: scalping.cancelAll },
]
const press = (name: string | RegExp) => userEvent.click(screen.getAllByRole('button', { name })[0])

it.each(actions)('says why the server sent nothing for $name', async ({ button, request }) => {
  request.mockRejectedValue(refused(503, answer({ unannounced: true })))
  await press(button)
  await waitFor(() => expect(error).toHaveBeenCalledExactlyOnceWith(WHY, 'orders'))
})

it.each(actions)('leaves $name an order announced to its event', async ({ button, request }) => {
  request.mockRejectedValue(refused(400, answer()))
  await press(button)
  await waitFor(() => expect(request).toHaveBeenCalledTimes(1))
  await new Promise((resolve) => setTimeout(resolve, 20))
  expect(error).not.toHaveBeenCalled()
})

it('says what Close All left open, when no order announced it', async () => {
  scalping.closeAll.mockResolvedValueOnce(answer())
  await press(/Close All/)
  await waitFor(() => expect(scalping.closeAll).toHaveBeenCalledTimes(1))
  scalping.closeAll.mockResolvedValueOnce(answer({ unannounced: true }))
  await press(/Close All/)
  await waitFor(() => expect(error).toHaveBeenCalledExactlyOnceWith(WHY, 'orders'))
})
