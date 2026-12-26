/**
 * The scalping page on a real position book: a Live broker sends its average
 * price as text.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useThemeStore } from '@/stores/themeStore'
import { render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import Scalping from './Scalping'

const CE = 'NIFTY28OCT2625000CE'
const PE = 'NIFTY28OCT2625000PE'

const scalping = vi.hoisted(() => ({
  getAllUnderlyings: vi.fn(),
  getExpiry: vi.fn(),
  getStrikes: vi.fn(),
  placeOrder: vi.fn(),
  closeLeg: vi.fn(),
  closeAll: vi.fn(),
  cancelAll: vi.fn(),
  getTracked: vi.fn(),
  getSLStates: vi.fn(),
  saveSL: vi.fn(),
  deleteSL: vi.fn(),
}))
const trading = vi.hoisted(() => ({
  getPositions: vi.fn(),
  getOrders: vi.fn(),
  getTrades: vi.fn(),
  getMultiQuotes: vi.fn(),
  getQuotes: vi.fn(),
}))
const toast = vi.hoisted(() => ({
  error: vi.fn(),
  success: vi.fn(),
  info: vi.fn(),
  warning: vi.fn(),
}))

vi.mock('@/api/scalping', () => ({ scalpingApi: scalping }))
vi.mock('@/api/trading', () => ({ tradingApi: trading }))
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
vi.mock('@/utils/toast', () => ({ showToast: toast }))
vi.mock('@/stores/authStore', () => {
  const state = { apiKey: 'test-key' }
  const useAuthStore = (select: (s: typeof state) => unknown) => select(state)
  return { useAuthStore: Object.assign(useAuthStore, { getState: () => state }) }
})

const ok = (data: unknown) => ({ status: 'success', data })
const leg = (symbol: string) => ({ symbol, lotsize: 75, tick_size: 0.05, exists: true })

/** A position as a Live book gives it: the average price is text. */
const held = (quantity: number, over: object = {}) => ({
  symbol: CE,
  exchange: 'NFO',
  product: 'NRML',
  quantity,
  average_price: '83.74',
  ltp: 85.1,
  pnl: 102,
  ...over,
})

async function openPage(positions: unknown[] = []) {
  trading.getPositions.mockResolvedValue(ok(positions))
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <Scalping />
    </QueryClientProvider>
  )
  await waitFor(() =>
    expect(screen.getByRole('combobox', { name: 'Call Strike' })).toHaveTextContent('25000')
  )
}

const press = async (name: RegExp | string) =>
  userEvent.click(await screen.findByRole('button', { name }))

beforeEach(() => {
  vi.clearAllMocks()
  localStorage.setItem('scalping.armed', '1')
  useThemeStore.setState({ appMode: 'live' })
  scalping.getAllUnderlyings.mockResolvedValue(ok(['NIFTY']))
  scalping.getExpiry.mockResolvedValue(ok(['28-OCT-26']))
  scalping.getStrikes.mockResolvedValue({
    status: 'success',
    underlying: 'NIFTY',
    expiry_date: '28-OCT-26',
    atm_strike: 25000,
    chain: [{ strike: 25000, ce: leg(CE), pe: leg(PE) }],
    fo_exchange: 'NFO',
    underlying_symbol: 'NIFTY',
    underlying_exchange: 'NSE_INDEX',
  })
  scalping.getTracked.mockResolvedValue(ok([{ symbol: CE, exchange: 'NFO', product: 'NRML' }]))
  scalping.getSLStates.mockResolvedValue(ok([]))
  scalping.placeOrder.mockResolvedValue({ status: 'success', orderid: '1', mode: 'live' })
  scalping.saveSL.mockImplementation(async (sl: object) => ok(sl))
  trading.getOrders.mockResolvedValue(ok({ orders: [] }))
  trading.getTrades.mockResolvedValue(ok([]))
  trading.getMultiQuotes.mockResolvedValue({ status: 'success', results: [] })
  trading.getQuotes.mockResolvedValue(ok({ ltp: 110 }))
})

afterEach(() => {
  localStorage.clear()
  useThemeStore.setState({ appMode: 'live' })
})

describe('A Live position', () => {
  it('gets a stop from its row although its average price is text', async () => {
    await openPage([held(75)])
    await press('Set')
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('83.74')).toBeInTheDocument()
    await userEvent.type(within(dialog).getByLabelText('Stop-loss price'), '78')
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(scalping.saveSL).toHaveBeenCalledTimes(1))
    expect(scalping.saveSL.mock.calls[0][0]).toMatchObject({
      symbol: CE,
      side: 'BUY',
      quantity: 75,
      entry_price: 83.74,
      initial_sl: 78,
    })
  })

  it('has no P&L, and the total no MTM, while its last price is not known', async () => {
    await openPage([held(75, { ltp: 0 })])
    const row = (await screen.findByRole('button', { name: 'Close' })).closest('tr')
    // The LTP, SL, TP, TSL, the open and the whole P&L, and no fills today.
    expect(within(row as HTMLElement).getAllByText('--')).toHaveLength(8)
    expect(within(row as HTMLElement).queryByText(/-\d/)).not.toBeInTheDocument()
    expect(screen.getByText('MTM:')).toHaveTextContent('MTM: --')
  })
})
