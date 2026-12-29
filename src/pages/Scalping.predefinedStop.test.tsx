/**
 * UI-03 and N-05 on the scalping terminal.
 *
 * The predefined stop-loss and target go to OpenAlgo with the order, as they
 * were entered, with a live tick younger than the page's freshness window to
 * measure them from; without one OpenAlgo asks for the price. OpenAlgo sets
 * the stop once it knows that the order opened a position, so the page never
 * does. An enabled value that cannot be used keeps the entry from being sent.
 * The web set the stop from the page after every order, a Sell that only took
 * from the position included.
 *
 * The same page harness also pins how many strikes the Call and Put lists
 * ask for (web 3024f59b63, openalgo#2654), in a describe of its own.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { expectControlsNamed } from '@/test/a11y-utils'
import { render, screen, userEvent, waitFor, within } from '@/test/test-utils'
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
const feed = vi.hoisted(() => ({ data: new Map<string, unknown>() }))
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
    data: feed.data,
    isConnected: true,
    isAuthenticated: true,
    isFallbackMode: false,
  }),
}))
vi.mock('@/hooks/useOrderEventRefresh', () => ({ useOrderEventRefresh: () => {} }))
vi.mock('@/components/scalping/ScalpChart', () => ({ ScalpChart: () => null }))
vi.mock('@/utils/toast', () => ({ showToast: toast }))
vi.mock('@/stores/authStore', () => ({
  useAuthStore: (select: (s: { apiKey: string }) => unknown) => select({ apiKey: 'test-key' }),
}))
vi.mock('@/stores/themeStore', () => ({
  onModeChange: () => () => {},
  useThemeStore: (select: (s: { appMode: string }) => unknown) => select({ appMode: 'live' }),
}))

function leg(symbol: string) {
  return { symbol, lotsize: 75, tick_size: 0.05, exists: true }
}

function mountPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <Scalping />
    </QueryClientProvider>
  )
}

async function predefinedStop(value: string) {
  const box = screen.getByTitle('Auto stop-loss on every entry')
  await userEvent.click(within(box).getByRole('checkbox'))
  if (value) await userEvent.type(within(box).getByRole('spinbutton'), value)
}

async function buyCall() {
  await waitFor(() => expect(scalping.getStrikes).toHaveBeenCalled())
  await userEvent.click(await screen.findByRole('button', { name: /Buy Call/ }))
}

/** An armed terminal on NIFTY with one expiry, one strike and empty books. */
function stubTerminal() {
  vi.clearAllMocks()
  localStorage.setItem('scalping.armed', '1')
  feed.data = new Map()
  scalping.getAllUnderlyings.mockResolvedValue({ status: 'success', data: ['NIFTY'] })
  scalping.getExpiry.mockResolvedValue({ status: 'success', data: ['28-OCT-26'] })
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
  scalping.getTracked.mockResolvedValue({ status: 'success', data: [] })
  scalping.getSLStates.mockResolvedValue({ status: 'success', data: [] })
  scalping.placeOrder.mockResolvedValue({ status: 'success', orderid: '1' })
  scalping.saveSL.mockImplementation(async (sl: Record<string, unknown>) => ({
    status: 'success',
    data: sl,
  }))
  trading.getPositions.mockResolvedValue({ status: 'success', data: [] })
  trading.getOrders.mockResolvedValue({ status: 'success', data: { orders: [] } })
  trading.getTrades.mockResolvedValue({ status: 'success', data: [] })
  trading.getMultiQuotes.mockResolvedValue({ status: 'success', results: [] })
}

// Web 3024f59b63 (#2654): the Call and Put strike lists reach 50 strikes
// either side of ATM, the most the strikes endpoint returns.
describe('Scalping strike lists', () => {
  beforeEach(stubTerminal)

  afterEach(() => {
    localStorage.clear()
  })

  it('asks for 50 strikes either side of ATM', async () => {
    mountPage()
    await waitFor(() => expect(scalping.getStrikes).toHaveBeenCalled())
    expect(scalping.getStrikes.mock.calls[0][3]).toBe(50)
  })
})

describe('Scalping controls', () => {
  beforeEach(stubTerminal)

  afterEach(() => {
    localStorage.clear()
  })

  it('each have a name, the caption beside them being plain text', async () => {
    const { container } = mountPage()
    await waitFor(() => expect(scalping.getStrikes).toHaveBeenCalled())
    for (const name of ['Exchange', 'Segment', 'Expiry', 'Call Strike', 'Product Type']) {
      expect(screen.getByRole('combobox', { name })).toBeInTheDocument()
    }
    await expectControlsNamed(container)
  })
})

describe('Scalping predefined stop-loss', () => {
  beforeEach(stubTerminal)

  afterEach(() => {
    localStorage.clear()
  })

  const tick = (ltp: number, ageMs = 0) =>
    new Map([[`NFO:${CE}`, { data: { ltp }, lastUpdate: Date.now() - ageMs }]])
  const sentLevels = async () => {
    await waitFor(() => expect(scalping.placeOrder).toHaveBeenCalledTimes(1))
    return scalping.placeOrder.mock.calls[0][0].predefined
  }

  it('goes with the order, measured from a live tick, and is left to OpenAlgo', async () => {
    feed.data = tick(150)
    mountPage()
    await predefinedStop('10')
    await buyCall()
    expect(await sentLevels()).toEqual({ sl: { value: 10, unit: 'PTS' }, price: 150 })
    // Whether the order opened a position is for OpenAlgo to say, also once
    // this page is closed: the page sets no stop and asks for no price.
    await waitFor(() => expect(screen.getByText(/^order \d+ms$/)).toBeInTheDocument())
    expect(scalping.saveSL).not.toHaveBeenCalled()
    expect(trading.getQuotes).not.toHaveBeenCalled()
  })

  it.each([
    ['no price for the leg', new Map()],
    ['only an old price', tick(150, 60_000)],
    ['a price of 0', tick(0)],
  ])('names no price to measure from when the feed has %s', async (_name, data) => {
    feed.data = data
    mountPage()
    await predefinedStop('10')
    await buyCall()
    expect(await sentLevels()).toEqual({ sl: { value: 10, unit: 'PTS' } })
  })

  it('sends a target alone in the unit it was entered in, and nothing when neither is on', async () => {
    feed.data = tick(150)
    mountPage()
    const box = screen.getByTitle('Auto target on every entry')
    await userEvent.click(within(box).getByRole('checkbox'))
    await userEvent.type(within(box).getByRole('spinbutton'), '20')
    await userEvent.click(within(box).getByRole('combobox'))
    await userEvent.click(await screen.findByRole('option', { name: '%' }))
    await buyCall()
    expect(await sentLevels()).toEqual({ target: { value: 20, unit: 'PCT' }, price: 150 })
    await userEvent.click(within(box).getByRole('checkbox'))
    // Longer than the gap within which two orders count as one press.
    await new Promise((resolve) => setTimeout(resolve, 150))
    await buyCall()
    await waitFor(() => expect(scalping.placeOrder).toHaveBeenCalledTimes(2))
    expect(scalping.placeOrder.mock.calls[1][0].predefined).toBeUndefined()
  })

  it('does not send an entry while the enabled stop-loss has no usable value', async () => {
    mountPage()
    await predefinedStop('')
    expect(screen.getByRole('alert')).toHaveTextContent('Enter a stop-loss above 0, or untick SL.')
    await buyCall()
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        'Order not sent. Enter a stop-loss above 0, or untick SL.'
      )
    )
    expect(scalping.placeOrder).not.toHaveBeenCalled()
  })
})

describe('Scalping One-Click wording (N-05)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    localStorage.setItem('scalping.armed', '0')
    scalping.getAllUnderlyings.mockResolvedValue({ status: 'success', data: ['NIFTY'] })
    scalping.getExpiry.mockResolvedValue({ status: 'success', data: [] })
    scalping.getTracked.mockResolvedValue({ status: 'success', data: [] })
    scalping.getSLStates.mockResolvedValue({ status: 'success', data: [] })
    trading.getPositions.mockResolvedValue({ status: 'success', data: [] })
    trading.getOrders.mockResolvedValue({ status: 'success', data: { orders: [] } })
    trading.getTrades.mockResolvedValue({ status: 'success', data: [] })
  })

  it('says One-Click is off, never disarmed', async () => {
    mountPage()
    await userEvent.click(await screen.findByRole('button', { name: /Buy Call/ }))
    expect(toast.error).toHaveBeenCalledWith('One-Click is off. Turn it on to trade.', 'orders')
    expect(scalping.placeOrder).not.toHaveBeenCalled()
  })
})
