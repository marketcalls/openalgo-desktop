/**
 * The four books across a refresh that fails and a change of mode, and the
 * CSV files they write.
 */

import type { ComponentType } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { captureCsv, EARLY_IN_INDIA } from '@/test/csvDownload'
import { act, render, screen, userEvent, waitFor } from '@/test/test-utils'

const api = vi.hoisted(() => ({
  getOrders: vi.fn(),
  getTrades: vi.fn(),
  getPositions: vi.fn(),
  getHoldings: vi.fn(),
}))
const mode = vi.hoisted(() => ({ listeners: new Set<() => void>() }))

vi.mock('@/api/trading', () => ({ tradingApi: api }))
vi.mock('@/stores/authStore', () => ({
  useAuthStore: () => ({ apiKey: 'test-api-key', user: { broker: 'zerodha' } }),
}))
vi.mock('@/stores/themeStore', async (original) => ({
  ...(await original<typeof import('@/stores/themeStore')>()),
  onModeChange: (listener: () => void) => {
    mode.listeners.add(listener)
    return () => mode.listeners.delete(listener)
  },
}))
vi.mock('@/hooks/useLivePrice', () => ({
  useLivePrice: (rows: unknown[]) => ({ data: rows, isLive: false, isPaused: false }),
  calculateLiveStats: (_rows: unknown[], stats: unknown) => stats,
}))
vi.mock('@/hooks/useOrderEventRefresh', () => ({ useOrderEventRefresh: () => {} }))
vi.mock('@/hooks/usePageVisibility', () => ({
  usePageVisibility: () => ({ isVisible: true, wasHidden: false, timeSinceHidden: 0 }),
}))
vi.mock('@/hooks/useSupportedExchanges', () => ({
  useSupportedExchanges: () => ({ isCrypto: false }),
}))
vi.mock('@/utils/toast', () => ({ showToast: { error: vi.fn(), success: vi.fn() } }))

import Holdings from './Holdings'
import OrderBook from './OrderBook'
import Positions from './Positions'
import TradeBook from './TradeBook'

const order = (symbol: string) => ({
  symbol,
  exchange: 'NSE',
  action: 'BUY',
  quantity: 10,
  price: 800,
  trigger_price: 0,
  pricetype: 'LIMIT',
  product: 'MIS',
  orderid: `O-${symbol}`,
  order_status: 'open',
  timestamp: '23-Dec-2026 10:00:00',
})
const trade = (symbol: string) => ({
  symbol,
  exchange: 'NSE',
  action: 'BUY',
  quantity: 10,
  average_price: 800,
  trade_value: 8000,
  product: 'MIS',
  orderid: `T-${symbol}`,
  timestamp: '23-Dec-2026 10:00:00',
})
const position = (symbol: string) => ({
  symbol,
  exchange: 'NFO',
  product: 'NRML',
  quantity: -65,
  average_price: 120.5,
  ltp: 139.75,
  pnl: -1251.25,
})
const holding = (symbol: string) => ({
  symbol,
  exchange: 'NSE',
  quantity: 40,
  average_price: 3110.5,
  ltp: 3010.5,
  product: 'CNC',
  pnl: -4000,
  pnlpercent: -3.21,
})
const ok = (data: unknown) => ({ status: 'success', data })
const ORDER_COUNTS = {
  total_buy_orders: 1,
  total_sell_orders: 0,
  total_completed_orders: 0,
  total_open_orders: 1,
  total_rejected_orders: 0,
}
const HOLDING_TOTALS = {
  totalholdingvalue: 120420,
  totalinvvalue: 124420,
  totalprofitandloss: -4000,
  totalpnlpercentage: -3.21,
}

interface Book {
  name: string
  Page: ComponentType
  read: ReturnType<typeof vi.fn>
  /** The server's answer with one row of `symbol`. */
  answer: (symbol: string) => unknown
  file: string
  /** The losing figure as the file must hold it. */
  loss?: string
}

const BOOKS: Book[] = [
  {
    name: 'Order Book',
    Page: OrderBook,
    read: api.getOrders,
    answer: (s) => ok({ orders: [order(s)], statistics: ORDER_COUNTS }),
    file: 'orderbook_2026-12-23.csv',
  },
  {
    name: 'Trade Book',
    Page: TradeBook,
    read: api.getTrades,
    answer: (s) => ok([trade(s)]),
    file: 'tradebook_2026-12-23.csv',
  },
  {
    name: 'Positions',
    Page: Positions,
    read: api.getPositions,
    answer: (s) => ok([position(s)]),
    file: 'positions_2026-12-23.csv',
    // The empty column is the strategy, which these tests do not read.
    loss: 'NRML,,-65,120.5,139.75,-1251.25,',
  },
  {
    name: 'Investor Summary',
    Page: Holdings,
    read: api.getHoldings,
    answer: (s) => ok({ holdings: [holding(s)], statistics: HOLDING_TOTALS }),
    file: 'holdings_2026-12-23.csv',
    loss: 'CNC,-4000,-3.21',
  },
]

const FAILED = { status: 'error', message: 'Broker session expired' }
const NOTE = /^As read at .* IST; the refresh at .* IST failed\. Broker session expired$/

const show = (Page: ComponentType) => render(<Page />)
const refresh = async () => userEvent.click(screen.getByRole('button', { name: /^refresh/i }))
const changeMode = () => act(() => mode.listeners.forEach((listener) => listener()))

beforeEach(() => {
  vi.clearAllMocks()
  mode.listeners.clear()
  localStorage.clear()
})
afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe.each(BOOKS)('$name', ({ Page, read, answer, file, loss }) => {
  it('keeps the rows last read when a refresh fails, and says when that was', async () => {
    read.mockResolvedValueOnce(answer('SBIN')).mockResolvedValueOnce(FAILED)
    show(Page)
    await screen.findByText('SBIN')
    expect(screen.queryByText(NOTE)).not.toBeInTheDocument()

    await refresh()
    expect(await screen.findByText(NOTE)).toBeInTheDocument()
    expect(screen.getByText('SBIN')).toBeInTheDocument()

    read.mockRejectedValueOnce(new Error('Network Error'))
    await refresh()
    expect(
      await screen.findByText(/^As read at .* IST; the refresh at .* IST failed\.$/)
    ).toBeInTheDocument()
    expect(screen.getByText('SBIN')).toBeInTheDocument()

    read.mockResolvedValueOnce(answer('INFY'))
    await refresh()
    expect(await screen.findByText('INFY')).toBeInTheDocument()
    expect(screen.queryByText(/^As read at/)).not.toBeInTheDocument()
  })

  it('shows the error when there is nothing to keep', async () => {
    read.mockResolvedValue(FAILED)
    show(Page)
    expect(await screen.findByText('Broker session expired')).toBeInTheDocument()
    expect(screen.queryByText(/^As read at/)).not.toBeInTheDocument()
  })

  it("never keeps one mode's rows as the other's", async () => {
    read.mockResolvedValueOnce(answer('SBIN')).mockResolvedValueOnce(FAILED)
    show(Page)
    await screen.findByText('SBIN')

    changeMode()
    expect(screen.queryByText('SBIN')).not.toBeInTheDocument()
    expect(await screen.findByText('Broker session expired')).toBeInTheDocument()
    expect(screen.queryByText('SBIN')).not.toBeInTheDocument()
    expect(screen.queryByText(/^As read at/)).not.toBeInTheDocument()
  })

  it('drops an answer that was on its way when the mode changed', async () => {
    let late: (value: unknown) => void = () => {}
    read
      .mockReturnValueOnce(
        new Promise((resolve) => {
          late = resolve
        })
      )
      .mockResolvedValueOnce(answer('INFY'))
    show(Page)
    await waitFor(() => expect(read).toHaveBeenCalledTimes(1))

    changeMode()
    await screen.findByText('INFY')
    await act(async () => late(answer('SBIN')))
    expect(screen.queryByText('SBIN')).not.toBeInTheDocument()
    expect(screen.getByText('INFY')).toBeInTheDocument()
  })

  it('exports by the day in India, with a loss as a number', async () => {
    vi.spyOn(Date, 'now').mockReturnValue(EARLY_IN_INDIA)
    const files = captureCsv()
    read.mockResolvedValue(answer('SBIN'))
    show(Page)
    await screen.findByText('SBIN')
    await userEvent.click(screen.getByRole('button', { name: /export/i }))

    expect(files.names).toEqual([file])
    expect(files.texts).toHaveLength(1)
    expect(files.texts[0]).toContain('SBIN')
    if (loss) expect(files.texts[0]).toContain(loss)
  })
})
