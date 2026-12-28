/**
 * The arrow keys on the scalping terminal place market orders. They do so once
 * a press, with One-Click on, and never when the same key moves something else.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, userEvent, waitFor } from '@/test/test-utils'
import Scalping from './Scalping'

const CE = 'NIFTY28OCT2625000CE'
const PE = 'NIFTY28OCT2625000PE'

const scalping = vi.hoisted(() => ({
  getUnderlyings: vi.fn(),
  getAllUnderlyings: vi.fn(),
  getExpiry: vi.fn(),
  search: vi.fn(),
  futures: vi.fn(),
  getStrikes: vi.fn(),
  getHistory: vi.fn(),
  placeOrder: vi.fn(),
  closeLeg: vi.fn(),
  closeAll: vi.fn(),
  cancelAll: vi.fn(),
  getTracked: vi.fn(),
  resetTracked: vi.fn(),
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
vi.mock('@/stores/authStore', () => ({
  useAuthStore: (select: (s: { apiKey: string }) => unknown) => select({ apiKey: 'test-key' }),
}))
vi.mock('@/stores/themeStore', () => {
  const state = { appMode: 'live' }
  const useThemeStore = (select: (s: typeof state) => unknown) => select(state)
  return {
    useThemeStore: Object.assign(useThemeStore, { getState: () => state }),
    onModeChange: () => () => {},
  }
})

function leg(symbol: string) {
  return { symbol, lotsize: 75, tick_size: 0.05, exists: true }
}

/** NIFTY with two strikes, the book empty, One-Click on unless told otherwise. */
async function openTerminal(oneClick = true) {
  if (oneClick) localStorage.setItem('scalping.armed', '1')
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <Scalping />
    </QueryClientProvider>
  )
  await waitFor(() => expect(scalping.getStrikes).toHaveBeenCalled())
  await waitFor(() =>
    expect(screen.getByRole('combobox', { name: 'Call Strike' })).toHaveTextContent('25000')
  )
}

const sent = () => scalping.placeOrder.mock.calls.map(([order]) => [order.action, order.symbol])

/** Give an order that should not go out the time to do so. */
async function expectNoOrder() {
  await new Promise((resolve) => setTimeout(resolve, 50))
  expect(sent()).toEqual([])
}

beforeEach(() => {
  vi.clearAllMocks()
  scalping.getAllUnderlyings.mockResolvedValue({ status: 'success', data: ['NIFTY'] })
  scalping.getExpiry.mockResolvedValue({ status: 'success', data: ['28-OCT-26'] })
  scalping.getStrikes.mockResolvedValue({
    status: 'success',
    underlying: 'NIFTY',
    expiry_date: '28-OCT-26',
    atm_strike: 25000,
    chain: [
      { strike: 25000, ce: leg(CE), pe: leg(PE) },
      { strike: 25050, ce: leg('NIFTY28OCT2625050CE'), pe: leg('NIFTY28OCT2625050PE') },
    ],
    fo_exchange: 'NFO',
    underlying_symbol: 'NIFTY',
    underlying_exchange: 'NSE_INDEX',
  })
  scalping.getTracked.mockResolvedValue({ status: 'success', data: [] })
  scalping.getSLStates.mockResolvedValue({ status: 'success', data: [] })
  scalping.placeOrder.mockResolvedValue({ status: 'success', orderid: '1' })
  scalping.closeAll.mockResolvedValue({ status: 'success' })
  scalping.cancelAll.mockResolvedValue({ status: 'success' })
  trading.getPositions.mockResolvedValue({ status: 'success', data: [] })
  trading.getOrders.mockResolvedValue({ status: 'success', data: { orders: [] } })
  trading.getTrades.mockResolvedValue({ status: 'success', data: [] })
  trading.getMultiQuotes.mockResolvedValue({ status: 'success', results: [] })
})

afterEach(() => {
  localStorage.clear()
})

describe('Scalping arrow keys', () => {
  it.each([
    ['ArrowUp', 'BUY', CE],
    ['ArrowDown', 'SELL', CE],
    ['ArrowRight', 'BUY', PE],
    ['ArrowLeft', 'SELL', PE],
  ])('%s places one order, however long it is held', async (key, action, symbol) => {
    await openTerminal()
    fireEvent.keyDown(document.body, { key })
    fireEvent.keyDown(document.body, { key, repeat: true })
    fireEvent.keyDown(document.body, { key, repeat: true })
    await waitFor(() => expect(sent()).toEqual([[action, symbol]]))
  })

  it('still trade after a button on the page was pressed', async () => {
    await openTerminal()
    screen.getByRole('button', { name: /Buy Call/ }).focus()
    await userEvent.keyboard('{ArrowDown}')
    await waitFor(() => expect(sent()).toEqual([['SELL', CE]]))
  })

  it.each(['Call Strike', 'Put Strike', 'Product Type', 'Segment'])(
    'only move the highlight while the %s list is open',
    async (name) => {
      await openTerminal()
      await userEvent.click(screen.getByRole('combobox', { name }))
      await screen.findByRole('listbox')
      await userEvent.keyboard('{ArrowDown}{ArrowUp}{ArrowRight}{ArrowLeft}')
      await expectNoOrder()
    }
  )

  it('only change the tab while a book tab has the focus', async () => {
    await openTerminal()
    await userEvent.click(screen.getAllByRole('tab')[0])
    await userEvent.keyboard('{ArrowRight}{ArrowLeft}{ArrowDown}{ArrowUp}')
    await expectNoOrder()
  })

  it('are no orders with Alt, Ctrl, Cmd or Shift: Alt and Left is Back', async () => {
    await openTerminal()
    for (const held of ['altKey', 'ctrlKey', 'metaKey', 'shiftKey']) {
      fireEvent.keyDown(document.body, { key: 'ArrowLeft', [held]: true })
    }
    await expectNoOrder()
  })
})

describe('Scalping F6 and F7', () => {
  it('close all and cancel all with One-Click off, from a field and from an open list', async () => {
    await openTerminal(false)
    screen.getAllByRole('spinbutton')[0].focus()
    await userEvent.keyboard('{F6}{F7}')
    await waitFor(() => expect(scalping.closeAll).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(scalping.cancelAll).toHaveBeenCalledTimes(1))

    await userEvent.click(screen.getByRole('combobox', { name: 'Call Strike' }))
    await screen.findByRole('listbox')
    await userEvent.keyboard('{F6}{F7}')
    await waitFor(() => expect(scalping.closeAll).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(scalping.cancelAll).toHaveBeenCalledTimes(2))
  })
})
