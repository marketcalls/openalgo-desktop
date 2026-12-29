/**
 * The scalping page on a real position book: a Live broker sends its average
 * price as text, every request says which mode the page showed, a row comes
 * only from a book of that mode read since the page has shown it, a list that
 * has not been read is not known, a row's Close is sent once while it has no
 * answer, and a row says when its stop does not protect it.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PHONE_QUERY } from '@/lib/breakpoints'
import { type AppMode, useThemeStore } from '@/stores/themeStore'
import {
  act,
  configure,
  fireEvent,
  render,
  screen,
  userEvent,
  waitFor,
  within,
} from '@/test/test-utils'
import type { ScalpingMode } from '@/types/scalping'
import Scalping from './Scalping'

// Drawing the whole page takes a loaded machine longer than the default second.
vi.setConfig({ testTimeout: 20_000 })
configure({ asyncUtilTimeout: 5_000 })

const CE = 'NIFTY28OCT2625000CE'
const PE = 'NIFTY28OCT2625000PE'
const STAY = { duration: Number.POSITIVE_INFINITY }
const ONE_CLICK_OFF = ' One-Click is off now. Turn it on again once you have checked the page.'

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
// What an order event makes the page read again.
const events = vi.hoisted(() => ({ readBooks: () => {} }))
vi.mock('@/hooks/useOrderEventRefresh', () => ({
  useOrderEventRefresh: (refresh: () => void, { events: on }: { events: string[] }) => {
    if (!on.includes('scalping_sl_update')) events.readBooks = refresh
  },
}))
/** The app's Socket.IO connection, with which the server tells of events. */
const socket = vi.hoisted(() => {
  const heard = new Map<string, Set<(payload?: unknown) => void>>()
  const of = (event: string) => heard.get(event) ?? heard.set(event, new Set()).get(event)
  return {
    on: (event: string, handler: () => void) => of(event)?.add(handler),
    off: (event: string, handler: () => void) => of(event)?.delete(handler),
    tell: (event: string, payload?: unknown) => {
      for (const handler of [...(of(event) ?? [])]) handler(payload)
    },
  }
})
vi.mock('@/components/socket/SocketProvider', () => ({
  useSocketContext: () => ({ socket, playAlertSound: () => {} }),
}))
vi.mock('@/components/scalping/ScalpChart', () => ({ ScalpChart: () => null }))
vi.mock('@/utils/toast', () => ({ showToast: toast }))
vi.mock('@/stores/authStore', () => {
  const state = { apiKey: 'test-key' }
  const useAuthStore = (select: (s: typeof state) => unknown) => select(state)
  return { useAuthStore: Object.assign(useAuthStore, { getState: () => state }) }
})

/** The mode OpenAlgo is in, whatever the page shows. */
let stored: ScalpingMode = 'live'
const ok = (data: unknown) => ({ status: 'success', data })
/** A book as OpenAlgo answers it: the sandbox's says so, a Live one does not. */
const book = (data: unknown) => ({ ...ok(data), ...(stored === 'analyze' && { mode: stored }) })
/** OpenAlgo is in `mode`, and so is the page. */
const bothIn = (mode: AppMode) => {
  stored = mode === 'live' ? 'live' : 'analyze'
  useThemeStore.setState({ appMode: mode })
}
/** The page hears of the mode OpenAlgo is in. */
const pageHears = (mode: AppMode) => act(async () => useThemeStore.getState().setAppMode(mode))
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

/** A stop of 95 on a long of 75, as OpenAlgo lists it. */
const stop = (over: object = {}) => ({
  symbol: CE,
  exchange: 'NFO',
  product: 'NRML',
  mode: 'live',
  side: 'BUY',
  entry_price: 100,
  quantity: 75,
  initial_sl: 95,
  trailing_enabled: false,
  trailing_step: 0,
  highest_price: 100,
  lowest_price: 100,
  current_sl: 95,
  target: 0,
  is_active: true,
  watched: true,
  ...over,
})
const nowStopped = (...stops: unknown[]) =>
  scalping.getSLStates.mockImplementation(async () => ({ ...ok(stops), mode: stored }))

/** A trade of today as the trade book gives it. */
const fill = (symbol: string, action: string, quantity: number, average_price: string) => ({
  symbol,
  exchange: 'NFO',
  product: 'NRML',
  action,
  quantity,
  average_price,
  orderid: `${symbol}-${action}`,
  timestamp: '',
})

/** An answer that is an error, as the page's requests throw it. */
const failure = (status: number, data: object) => ({
  message: `Request failed with status code ${status}`,
  response: { status, data: { status: 'error', ...data } },
})

/** An answer that comes when the test says so. */
function later() {
  let answer: (value: object) => void = () => {}
  let refuse: (reason: unknown) => void = () => {}
  const promise = new Promise((resolve, reject) => {
    answer = resolve
    refuse = reject
  })
  return { promise, answer, refuse }
}

/** `positions` in the book of the mode OpenAlgo is in, from now on. */
const nowHeld = (...positions: unknown[]) =>
  trading.getPositions.mockImplementation(async () => book(positions))

/** The contracts of the scalping list, whose answer always names its mode. */
const nowTracked = (...symbols: string[]) =>
  scalping.getTracked.mockImplementation(async () => ({
    ...ok(symbols.map((symbol) => ({ symbol, exchange: 'NFO', product: 'NRML' }))),
    mode: stored,
  }))

/** With the app's own minute in which a book that was read is not read again. */
const appCache = () =>
  new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 60_000 } } })

function openPage(positions: unknown[] = [], cache = appCache()) {
  nowHeld(...positions)
  return showPage(cache)
}

async function showPage(cache: QueryClient) {
  const page = render(
    <QueryClientProvider client={cache}>
      <Scalping />
    </QueryClientProvider>
  )
  await waitFor(() =>
    expect(screen.getByRole('combobox', { name: 'Call Strike' })).toHaveTextContent('25000')
  )
  return page
}

const press = async (name: RegExp | string) =>
  userEvent.click(await screen.findByRole('button', { name }))

/** Longer than the gap within which two orders count as one press. */
const pause = () => act(() => new Promise((resolve) => setTimeout(resolve, 150)))

beforeEach(() => {
  vi.clearAllMocks()
  for (const request of [scalping.closeLeg, scalping.closeAll, scalping.cancelAll]) {
    request.mockReset()
  }
  localStorage.setItem('scalping.armed', '1')
  bothIn('live')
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
  nowTracked(CE)
  nowStopped()
  scalping.placeOrder.mockResolvedValue({ status: 'success', orderid: '1', mode: 'live' })
  scalping.saveSL.mockImplementation(async (sl: object) => ok(sl))
  trading.getOrders.mockImplementation(async () => book({ orders: [] }))
  trading.getTrades.mockImplementation(async () => book([]))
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

  it('without an average is measured from the last price its row shows', async () => {
    await openPage([held(75, { average_price: '0.00', ltp: 110 })])
    await press('Set')
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('Entry').parentElement).toHaveTextContent('Entry--')
    expect(within(dialog).getByText('LTP').parentElement).toHaveTextContent('LTP110.00')
    await userEvent.type(within(dialog).getByLabelText('Stop-loss price'), '100')
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(scalping.saveSL).toHaveBeenCalledTimes(1))
    expect(scalping.saveSL.mock.calls[0][0]).toMatchObject({ entry_price: 110, initial_sl: 100 })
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

// Nubra has one word for a carried position: it takes NRML and shows CNC.
describe('A carried position that the broker shows as CNC', () => {
  it('is listed as the NRML one, with its stop, its quantity and its Close', async () => {
    nowStopped(stop())
    trading.getTrades.mockImplementation(async () =>
      book([{ ...fill(CE, 'BUY', 75, '83.74'), product: 'CNC' }])
    )
    await openPage([held(75, { product: 'CNC' })])
    // One row, of the fills and the position together, with the stop's level.
    expect(await screen.findAllByRole('button', { name: 'Close' })).toHaveLength(1)
    expect(await screen.findByText('95.00')).toBeInTheDocument()
    await press('Edit')
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('Qty').parentElement).toHaveTextContent('Qty75')
    await userEvent.keyboard('{Escape}')
    scalping.closeLeg.mockResolvedValue({ status: 'success' })
    await press('Close')
    await waitFor(() => expect(scalping.closeLeg).toHaveBeenCalledTimes(1))
    // The product that OpenAlgo sends, and has the stop under.
    expect(scalping.closeLeg.mock.calls[0][0]).toMatchObject({
      symbol: CE,
      product: 'NRML',
      action: 'SELL',
      quantity: 75,
    })
  })

  it('is not the intraday position of the same contract', async () => {
    await openPage([held(75, { product: 'MIS' })])
    expect(await screen.findByText('No positions or trades today')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Close' })).not.toBeInTheDocument()
  })
})

// Motilal Oswal has one product for F&O: MIS and NRML are both carried, and the
// position is shown as NRML.
describe('A broker without MIS on F&O', () => {
  const nrmlOnly = () =>
    scalping.getTracked.mockImplementation(async () => ({
      ...ok([{ symbol: CE, exchange: 'NFO', product: 'NRML' }]),
      mode: stored,
      ...(stored === 'live' && { nrml_only: ['NFO', 'BFO', 'MCX', 'CDS'] }),
    }))
  const products = async () => {
    await userEvent.click(screen.getByRole('combobox', { name: 'Product Type' }))
    const options = await screen.findAllByRole('option')
    return options.map((option) => option.textContent)
  }

  it('is offered NRML only', async () => {
    nrmlOnly()
    await openPage([held(75)])
    await screen.findByRole('button', { name: 'Close' })
    expect(await products()).toEqual(['NRML'])
  })

  it('gets NRML in Live although MIS was chosen in Analyzer', async () => {
    nrmlOnly()
    bothIn('analyzer')
    await openPage()
    expect(await products()).toEqual(['MIS', 'NRML'])
    await userEvent.click(screen.getByRole('option', { name: 'MIS' }))
    expect(screen.getByRole('combobox', { name: 'Product Type' })).toHaveTextContent('MIS')
    stored = 'live'
    nowHeld(held(75))
    await pageHears('live')
    await screen.findByRole('button', { name: 'Close' })
    expect(screen.getByRole('combobox', { name: 'Product Type' })).toHaveTextContent('NRML')
    // A mode that was switched elsewhere turned it off.
    await userEvent.click(screen.getByRole('switch', { name: 'One-Click' }))
    fireEvent.click(screen.getByRole('button', { name: /Buy Call/ }))
    await waitFor(() => expect(scalping.placeOrder).toHaveBeenCalledTimes(1))
    expect(scalping.placeOrder.mock.calls[0][0]).toMatchObject({ product: 'NRML', mode: 'live' })
  })
})

describe('The mode a request is for', () => {
  const LIVE_NOW =
    'OpenAlgo is in Live mode now, and this page still showed Analyzer. Nothing was sent. Check the page and try again.'
  const refusal = failure(409, { message: LIVE_NOW, mode: 'live' })

  it('is sent with a Close, and a refusal is shown and the page follows', async () => {
    bothIn('analyzer')
    await openPage([held(75, { average_price: 83.74 })])
    scalping.closeLeg.mockRejectedValue(refusal)
    await press('Close')
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(LIVE_NOW + ONE_CLICK_OFF))
    expect(scalping.closeLeg.mock.calls[0][0]).toMatchObject({ quantity: 75, mode: 'analyze' })
    expect(useThemeStore.getState().appMode).toBe('live')
  })

  it.each([
    { button: /Close All/, request: scalping.closeAll },
    { button: /Cancel All/, request: scalping.cancelAll },
  ])('is sent with $button', async ({ button, request }) => {
    bothIn('analyzer')
    await openPage()
    request.mockRejectedValue(refusal)
    await press(button)
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(LIVE_NOW + ONE_CLICK_OFF))
    expect(request).toHaveBeenCalledWith('analyze')
  })

  it('turns One-Click off when it was the wrong one, so the next key press is no order', async () => {
    bothIn('analyzer')
    await openPage()
    scalping.placeOrder.mockRejectedValueOnce(refusal)
    fireEvent.keyDown(window, { key: 'ArrowUp' })
    await pause()
    // Meant for the sandbox like the first, and the page shows Live by now.
    await waitFor(() => expect(useThemeStore.getState().appMode).toBe('live'))
    fireEvent.keyDown(window, { key: 'ArrowUp' })
    await pause()
    expect(scalping.placeOrder.mock.calls.map(([order]) => order.mode)).toEqual(['analyze'])
    expect(toast.error).toHaveBeenCalledWith(LIVE_NOW + ONE_CLICK_OFF)
    expect(screen.getByRole('switch', { name: 'One-Click' })).not.toBeChecked()
    // F6 and F7 always work.
    scalping.closeAll.mockResolvedValue({ status: 'success', results: [] })
    scalping.cancelAll.mockResolvedValue({ status: 'success' })
    fireEvent.keyDown(window, { key: 'F6' })
    fireEvent.keyDown(window, { key: 'F7' })
    await waitFor(() => expect(scalping.closeAll).toHaveBeenCalledWith('live'))
    expect(scalping.cancelAll).toHaveBeenCalledWith('live')
  })

  it('turns One-Click off before the page shows the other mode', async () => {
    bothIn('analyzer')
    await openPage()
    const first = later()
    scalping.placeOrder.mockReturnValueOnce(first.promise)
    fireEvent.keyDown(window, { key: 'ArrowUp' })
    await pause()
    // The next key press comes at the very moment the mode changes.
    const stop = useThemeStore.subscribe(() => fireEvent.keyDown(window, { key: 'ArrowUp' }))
    await act(async () => first.refuse(refusal))
    stop()
    expect(useThemeStore.getState().appMode).toBe('live')
    expect(scalping.placeOrder).toHaveBeenCalledTimes(1)
  })

  it('says that One-Click is off when it was turned on while the request was under way', async () => {
    localStorage.setItem('scalping.armed', '0')
    bothIn('analyzer')
    await openPage()
    const cancel = later()
    scalping.cancelAll.mockReturnValue(cancel.promise)
    fireEvent.keyDown(window, { key: 'F7' })
    await userEvent.click(screen.getByRole('switch', { name: 'One-Click' }))
    await act(async () => cancel.refuse(refusal))
    expect(screen.getByRole('switch', { name: 'One-Click' })).not.toBeChecked()
    expect(toast.error).toHaveBeenCalledWith(LIVE_NOW + ONE_CLICK_OFF)
  })

  it('says nothing of One-Click when it was off already', async () => {
    localStorage.setItem('scalping.armed', '0')
    bothIn('analyzer')
    await openPage()
    scalping.cancelAll.mockRejectedValue(refusal)
    fireEvent.keyDown(window, { key: 'F7' })
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(LIVE_NOW))
  })

  it('that was switched elsewhere turns One-Click off and is told', async () => {
    bothIn('analyzer')
    await openPage()
    // Telegram has switched it. The next press comes before the page is drawn again.
    act(() => {
      useThemeStore.getState().setAppMode('live')
      fireEvent.keyDown(window, { key: 'ArrowUp' })
    })
    await pause()
    expect(scalping.placeOrder).not.toHaveBeenCalled()
    expect(screen.getByRole('switch', { name: 'One-Click' })).not.toBeChecked()
    expect(toast.error).toHaveBeenCalledWith(
      `OpenAlgo was switched to Live mode, not from this page.${ONE_CLICK_OFF}`,
      undefined,
      STAY
    )
  })

  it('that the trader switches on this page leaves One-Click on', async () => {
    bothIn('analyzer')
    await openPage()
    act(() => {
      useThemeStore.setState({ isTogglingMode: true })
      useThemeStore.getState().setAppMode('live')
      useThemeStore.setState({ isTogglingMode: false })
    })
    await pause()
    expect(screen.getByRole('switch', { name: 'One-Click' })).toBeChecked()
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('leaves a refusal of the sandbox itself to the message that tells of it already', async () => {
    bothIn('analyzer')
    await openPage([held(75)])
    const busy = failure(409, { message: 'Position is busy', mode: 'analyze' })
    scalping.closeLeg.mockRejectedValue(busy)
    await press('Close')
    await waitFor(() => expect(scalping.closeLeg).toHaveBeenCalledTimes(1))
    await pause()
    expect(toast.error).not.toHaveBeenCalled()
    expect(screen.getByRole('switch', { name: 'One-Click' })).toBeChecked()
  })
})

describe('The book a row comes from', () => {
  const closeButton = () => screen.queryByRole('button', { name: 'Close' })
  const sandboxLong = held(75, { average_price: 83.74 })
  /** Telegram, the API or an AI client switches OpenAlgo; the page does not know yet. */
  const switchedTo = (mode: ScalpingMode, ...positions: unknown[]) => {
    stored = mode
    nowHeld(...positions)
  }

  it('is never the sandbox under Live, so its Close is no real order', async () => {
    await openPage()
    switchedTo('analyze', sandboxLong)
    await act(async () => events.readBooks())
    await pageHears('analyzer')
    expect(await screen.findByRole('button', { name: 'Close' })).toBeInTheDocument()
    switchedTo('live')
    await pageHears('live')
    await pause()
    if (closeButton()) await press('Close')
    expect(scalping.closeLeg).not.toHaveBeenCalled()
    expect(closeButton()).not.toBeInTheDocument()
  })

  const row = { symbol: CE, exchange: 'NFO', product: 'NRML', action: 'BUY', timestamp: '' }
  it.each([
    ['positions', 'Positions', () => trading.getPositions, [sandboxLong]],
    ['orders', 'Order Book', () => trading.getOrders, { orders: [{ ...row, orderid: '1' }] }],
    ['trades', 'Trade Book', () => trading.getTrades, [{ ...row, orderid: '1', quantity: 75 }]],
  ])('has no %s of the other mode', async (_name, tab, read, data) => {
    await openPage()
    read().mockResolvedValue({ ...ok(data), mode: 'analyze' })
    await act(async () => events.readBooks())
    await userEvent.click(screen.getByRole('tab', { name: tab }))
    expect(screen.getByRole('tabpanel')).not.toHaveTextContent(CE)
  })

  it('is not widened by the scalping list of the other mode', async () => {
    // Held at the broker, and not from this terminal.
    await openPage([held(75, { symbol: PE })])
    scalping.getTracked.mockResolvedValue({
      ...ok([{ symbol: PE, exchange: 'NFO', product: 'NRML' }]),
      mode: 'analyze',
    })
    await act(async () => events.readBooks())
    expect(closeButton()).not.toBeInTheDocument()
  })

  /** Back to Live, with an answer to its position read that comes when the test says so. */
  const liveBookLater = () => {
    const read = later()
    stored = 'live'
    trading.getPositions.mockReturnValue(read.promise)
    return read
  }

  it('is read again after a mode change before a Close is possible', async () => {
    await openPage([held(75)])
    expect(await screen.findByRole('button', { name: 'Close' })).toBeInTheDocument()
    switchedTo('analyze')
    await pageHears('analyzer')
    // Sold down at the broker meanwhile. The day's trades are there first:
    // alone they would show the position as flat.
    const read = liveBookLater()
    trading.getTrades.mockResolvedValue(ok([{ ...row, orderid: '1', quantity: 75 }]))
    await pageHears('live')
    expect(closeButton()).not.toBeInTheDocument()
    expect(screen.getByText('Reading your positions')).toBeInTheDocument()
    expect(screen.getByText('MTM:')).toHaveTextContent('MTM: --')
    await act(async () => read.answer(ok([held(30)])))
    await press('Close')
    expect(scalping.closeLeg.mock.calls.map(([order]) => order.quantity)).toEqual([30])
  })

  it.each(['an order', 'a stop'])('is read again after a refusal of %s', async (refused) => {
    await openPage([held(75)])
    await screen.findByRole('button', { name: 'Close' })
    switchedTo('analyze', sandboxLong)
    await pageHears('analyzer')
    await screen.findByRole('button', { name: 'Close' })
    const read = liveBookLater()
    const refusal = failure(409, { message: 'OpenAlgo is in Live mode now.', mode: 'live' })
    if (refused === 'an order') {
      scalping.placeOrder.mockRejectedValueOnce(refusal)
      // The switch the page heard of has turned it off.
      await userEvent.click(screen.getByRole('switch', { name: 'One-Click' }))
      await press(/Buy Call/)
    } else {
      scalping.saveSL.mockRejectedValueOnce(refusal)
      await press('Set')
      await userEvent.type(await screen.findByLabelText('Stop-loss price'), '78')
      await press('Save')
      await userEvent.keyboard('{Escape}')
    }
    await waitFor(() => expect(useThemeStore.getState().appMode).toBe('live'))
    await pause()
    expect(closeButton()).not.toBeInTheDocument()
    await act(async () => read.answer(ok([])))
    expect(await screen.findByText('No positions or trades today')).toBeInTheDocument()
    expect(closeButton()).not.toBeInTheDocument()
  })

  it('is read again when the page opens, as the mode can have changed meanwhile', async () => {
    const cache = appCache()
    const { unmount } = await openPage([held(75)], cache)
    await screen.findByRole('button', { name: 'Close' })
    unmount()
    await openPage([], cache)
    await pause()
    expect(closeButton()).not.toBeInTheDocument()
  })

  it('says so when it could not be read, and not that nothing is held', async () => {
    await openPage()
    switchedTo('analyze')
    await pageHears('analyzer')
    trading.getPositions.mockRejectedValue(new Error('Network Error'))
    await pageHears('live')
    expect(await screen.findByText(/Your positions could not be read/)).toBeInTheDocument()
    expect(screen.queryByText('No positions or trades today')).not.toBeInTheDocument()
  })
})

describe('The trades of the day, while they are not read', () => {
  // Half of the call is still held, and the put is flat: -1780.50 and -2250.00
  // are booked, and 102.00 is open.
  const fills = [
    fill(CE, 'BUY', 150, '83.74'),
    fill(CE, 'SELL', 75, '60.00'),
    fill(PE, 'BUY', 75, '90.00'),
    fill(PE, 'SELL', 75, '60.00'),
  ]
  const tab = (name: string) => screen.getByRole('tab', { name })
  const mtm = () => screen.getByText('MTM:')
  const matchMedia = window.matchMedia

  afterEach(() => {
    window.matchMedia = matchMedia
  })

  /** What a row and the MTM show of the trades: nothing, and Close is on. */
  function expectNotKnown(close: HTMLElement) {
    expect(close).toHaveAttribute('aria-disabled', 'false')
    expect(mtm()).toHaveTextContent('MTM: --')
    // Not the colour of a figure, not even of 0.
    expect(within(mtm()).getByText('--')).toHaveClass('text-text-3')
    const row = within(close.closest('li, tr') as HTMLElement)
    // The open part is known: 75 at 85.10 against 83.74.
    expect(row.getByText('102.00')).toBeInTheDocument()
    expect(row.queryByText('0.00')).not.toBeInTheDocument()
    expect(row.queryByText('0')).not.toBeInTheDocument()
    // SL, TP, TSL, R. P&L, P&L, and the quantity and the price of both sides.
    expect(row.getAllByText('--')).toHaveLength(9)
  }

  it.each([
    ['a table', false],
    ['a phone', true],
  ])('are not known on %s: Close is there, and the MTM is --', async (_name, phone) => {
    window.matchMedia = (query) => ({
      ...matchMedia(query),
      matches: phone && query === PHONE_QUERY,
    })
    nowTracked(CE, PE)
    trading.getTrades.mockImplementation(async () => book(fills))
    await openPage([held(75)])
    await waitFor(() => expect(mtm()).toHaveTextContent('MTM: -3928.50'))
    stored = 'analyze'
    await pageHears('analyzer')

    const [trades, orders] = [later(), later()]
    stored = 'live'
    trading.getTrades.mockReturnValue(trades.promise)
    trading.getOrders.mockReturnValue(orders.promise)
    await pageHears('live')
    expectNotKnown(await screen.findByRole('button', { name: 'Close' }))
    await userEvent.click(tab('Order Book'))
    expect(screen.getByRole('tabpanel')).toHaveTextContent('Reading your orders')
    await userEvent.click(tab('Trade Book'))
    expect(screen.getByRole('tabpanel')).toHaveTextContent('Reading your trades')

    await act(async () => {
      trades.refuse(new Error('Network Error'))
      orders.refuse(new Error('Network Error'))
    })
    await waitFor(() =>
      expect(screen.getByRole('tabpanel')).toHaveTextContent(/Your trades could not be read/)
    )
    await userEvent.click(tab('Order Book'))
    expect(screen.getByRole('tabpanel')).toHaveTextContent(/Your orders could not be read/)
    await userEvent.click(tab('Positions'))
    const close = await screen.findByRole('button', { name: 'Close' })
    expectNotKnown(close)
    await userEvent.click(close)
    expect(scalping.closeLeg.mock.calls.map(([order]) => order.quantity)).toEqual([75])

    trading.getTrades.mockResolvedValue(ok(fills))
    await act(async () => events.readBooks())
    await waitFor(() => expect(mtm()).toHaveTextContent('MTM: -3928.50'))
  })

  it('are not said to be none when nothing is held', async () => {
    trading.getTrades.mockRejectedValue(new Error('Network Error'))
    await openPage()
    expect(
      await screen.findByText(/^No open positions\. Your trades could not be read/)
    ).toBeVisible()
    expect(mtm()).toHaveTextContent('MTM: --')
  })

  it('are not said to be none while the scalping list is not read', async () => {
    scalping.getTracked.mockRejectedValue(new Error('Network Error'))
    trading.getTrades.mockImplementation(async () => book(fills))
    await openPage()
    await userEvent.click(tab('Trade Book'))
    expect(screen.getByRole('tabpanel')).toHaveTextContent(/Your trades could not be read/)
    await userEvent.click(tab('Order Book'))
    expect(screen.getByRole('tabpanel')).toHaveTextContent(/Your orders could not be read/)
  })
})

describe('Positions that could not be read', () => {
  const NOT_READ =
    "Your positions could not be read, so none are shown. OpenAlgo tries again every few seconds. If a position cannot wait, close it in your broker's own app."
  /** With the app's own retry, one second after a read that failed. */
  const retryingCache = () =>
    new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 60_000 } } })
  const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))
  const closeButton = () => screen.queryByRole('button', { name: 'Close' })
  const shortestWait = (asked: number[]) =>
    Math.min(...asked.slice(1).map((at, i) => at - asked[i]))

  /** The page, opened again while `read` fails, and the times at which it was asked. */
  async function openedAgainFailing(read: typeof trading.getPositions) {
    const cache = retryingCache()
    const before = await openPage([held(75)], cache)
    await screen.findByRole('button', { name: 'Close' })
    before.unmount()
    vi.useFakeTimers({ shouldAdvanceTime: true })
    const asked: number[] = []
    read.mockImplementation(async () => {
      asked.push(Date.now())
      throw new Error('Network Error')
    })
    return { asked, page: await showPage(cache) }
  }

  afterEach(() => {
    vi.useRealTimers()
  })

  it.each([
    ['positions', trading.getPositions, () => nowHeld(held(75))],
    ['scalping list', scalping.getTracked, () => nowTracked(CE)],
  ])('are read again by themselves until the %s is there', async (_name, read, answers) => {
    const { asked } = await openedAgainFailing(read)
    await pass(16_000)
    expect(asked.length).toBeGreaterThanOrEqual(3)
    expect(shortestWait(asked)).toBeGreaterThanOrEqual(5_000)
    expect(screen.getByText(NOT_READ)).toBeInTheDocument()
    expect(closeButton()).not.toBeInTheDocument()

    // What to do stays on the page while they are asked for again.
    const slow = later()
    read.mockReturnValue(slow.promise)
    await pass(6_000)
    expect(screen.getByText(NOT_READ)).toBeInTheDocument()

    answers()
    await act(async () => slow.refuse(new Error('Network Error')))
    await pass(6_000)
    expect(closeButton()).toBeInTheDocument()
    const calls = read.mock.calls.length
    await pass(12_000)
    expect(read).toHaveBeenCalledTimes(calls)
  })

  it.each([
    ['positions', trading.getPositions],
    ['scalping list', scalping.getTracked],
  ])('are never shown with older trades once the %s is there', async (_name, read) => {
    const mtm = () => screen.getByText('MTM:')
    const fills = [fill(CE, 'BUY', 150, '83.74'), fill(CE, 'SELL', 75, '60.00')]
    trading.getTrades.mockImplementation(async () => book(fills))
    await openedAgainFailing(read)
    await pass(1_000)
    const [trades, orders] = [trading.getTrades, trading.getOrders].map((list) => list.mock.calls)
    const [tradesBefore, ordersBefore] = [trades.length, orders.length]

    // The other half is sold in the broker's own app, and no event tells the page.
    const slow = later()
    trading.getTrades.mockReturnValue(slow.promise)
    nowHeld()
    nowTracked(CE)
    await pass(6_000)
    // A Close sells what its row shows, so there is none for what is sold.
    expect(closeButton()).not.toBeInTheDocument()
    expect(mtm()).toHaveTextContent('MTM: --')
    expect(screen.getByText('No open positions. Reading your trades')).toBeInTheDocument()
    expect([trades.length, orders.length]).toEqual([tradesBefore + 1, ordersBefore + 1])

    // Nor does a read that fails bring the older ones back.
    trading.getTrades.mockRejectedValue(new Error('Network Error'))
    await act(async () => slow.refuse(new Error('Network Error')))
    await pass(2_000)
    expect(screen.getByText(/^No open positions\. Your trades could not be read/)).toBeVisible()
    expect(mtm()).toHaveTextContent('MTM: --')

    trading.getTrades.mockImplementation(async () =>
      book([...fills, { ...fill(CE, 'SELL', 75, '50.00'), orderid: 'at the broker' }])
    )
    await act(async () => events.readBooks())
    await pass(1_000)
    // Bought for 12561.00, sold for 4500.00 and 3750.00.
    expect(mtm()).toHaveTextContent('MTM: -4311.00')
  })

  it('are not asked for sooner when the scalping list comes back first', async () => {
    const list = scalping.getTracked.getMockImplementation()
    scalping.getTracked.mockRejectedValue(new Error('Network Error'))
    if (list) scalping.getTracked.mockImplementationOnce(list)
    const { asked } = await openedAgainFailing(trading.getPositions)
    await pass(1_000)
    nowTracked(CE)
    await pass(10_000)
    expect(asked.length).toBeGreaterThanOrEqual(3)
    expect(shortestWait(asked)).toBeGreaterThanOrEqual(5_000)
  })

  it('are the only ones that have the other lists read twice', async () => {
    await openPage([held(75)], retryingCache())
    await screen.findByRole('button', { name: 'Close' })
    await pause()
    const { getPositions, getOrders, getTrades } = trading
    for (const read of [getPositions, getOrders, getTrades, scalping.getTracked]) {
      expect(read).toHaveBeenCalledTimes(1)
    }
  })

  it('are not read again once the page is left', async () => {
    const { asked, page } = await openedAgainFailing(trading.getPositions)
    await pass(6_000)
    expect(asked.length).toBeGreaterThanOrEqual(2)
    page.unmount()
    const before = asked.length
    await pass(20_000)
    expect(asked).toHaveLength(before)
  })

  it('are not looked for at the broker in Analyzer', async () => {
    bothIn('analyzer')
    trading.getPositions.mockRejectedValue(new Error('Network Error'))
    await showPage(appCache())
    expect(await screen.findByText(/^Your positions could not be read/)).toHaveTextContent(
      /tries again every few seconds\.$/
    )
  })
})

describe('Close on a row', () => {
  it('holds up no Close of the same contract in the other mode', async () => {
    await openPage([held(75)])
    const live = later()
    scalping.closeLeg.mockReturnValueOnce(live.promise).mockResolvedValue({ status: 'success' })
    await press('Close')
    for (const mode of ['analyzer', 'live'] as const) {
      stored = mode === 'live' ? 'live' : 'analyze'
      await pageHears(mode)
      await press('Close')
    }
    // The Live one has no answer yet, so the last press sent nothing.
    expect(scalping.closeLeg.mock.calls.map(([order]) => order.mode)).toEqual(['live', 'analyze'])
    expect(await screen.findByRole('button', { name: 'Close' })).toHaveAttribute(
      'aria-disabled',
      'true'
    )
  })

  it('is off until it is answered, so a second press sends nothing', async () => {
    await openPage([held(75)])
    const close = later()
    scalping.closeLeg.mockReturnValueOnce(close.promise)
    const button = await screen.findByRole('button', { name: 'Close' })
    button.focus()
    await userEvent.keyboard('{Enter}{Enter}')
    expect(scalping.closeLeg).toHaveBeenCalledTimes(1)
    expect(button).toHaveAttribute('aria-disabled', 'true')
    // F6 is never held up.
    scalping.closeAll.mockResolvedValue({ status: 'success', results: [] })
    fireEvent.keyDown(button, { key: 'F6' })
    expect(scalping.closeAll).toHaveBeenCalledTimes(1)
    await act(async () => close.answer({ status: 'error', message: 'Not enough margin' }))
    expect(button).toHaveAttribute('aria-disabled', 'false')
    scalping.closeLeg.mockResolvedValue({ status: 'success' })
    await userEvent.keyboard('{Enter}')
    expect(scalping.closeLeg).toHaveBeenCalledTimes(2)
  })

  it('is on again after a request that failed, and holds no other row up', async () => {
    nowTracked(CE, PE)
    await openPage([held(75), held(75, { symbol: PE })])
    const close = later()
    scalping.closeLeg.mockReturnValueOnce(close.promise).mockResolvedValue({ status: 'success' })
    const [call, put] = await screen.findAllByRole('button', { name: 'Close' })
    await userEvent.click(call)
    await userEvent.click(put)
    expect(scalping.closeLeg.mock.calls.map(([order]) => order.symbol)).toEqual([CE, PE])
    await act(async () => close.refuse(new Error('Network Error')))
    expect(call).toHaveAttribute('aria-disabled', 'false')
  })
})

describe('A row whose stop does not protect it', () => {
  it('says Not watched while no price reaches the stop', async () => {
    nowStopped(stop({ watched: false }))
    await openPage([held(75)])
    expect(await screen.findByText('Not watched')).toBeInTheDocument()
  })

  it('says On hold, and for which order, while the stop sends nothing beside it', async () => {
    nowStopped(stop({ waits_for: 'order 2612280001' }))
    await openPage([held(75)])
    expect(await screen.findByText('On hold')).toBeInTheDocument()
    expect(screen.getByText(/while order 2612280001 may still close/)).toBeInTheDocument()
  })

  it.each([
    ['retrying', 'Trying again'],
    ['needs_you', 'Needs you'],
    ['needs_you_retrying', 'Needs you, trying again'],
  ] as const)('says of an exit that has not got through (%s)', async (exit_state, title) => {
    const exit_message = 'The last exit did not get through: No margin.'
    nowStopped(stop({ exit_state, exit_message }))
    await openPage([held(75)])
    expect(await screen.findByText(title)).toBeInTheDocument()
    expect(screen.getByText(exit_message)).toBeInTheDocument()
  })

  it('says Not watched beside Needs you while no price reaches the stop', async () => {
    const exit_message = 'The broker has not confirmed your SELL of 75.'
    nowStopped(stop({ watched: false, exit_state: 'needs_you', exit_message }))
    await openPage([held(75)])
    expect(await screen.findByText('Needs you')).toBeInTheDocument()
    expect(screen.getByText(exit_message)).toBeInTheDocument()
    expect(screen.getByText('Not watched')).toBeInTheDocument()
    expect(screen.getByText(/No prices are reaching OpenAlgo/)).toBeInTheDocument()
  })

  it('says Wrong side when the stop is for a short and a long is held', async () => {
    nowStopped(stop({ side: 'SELL', initial_sl: 115, current_sl: 115 }))
    await openPage([held(75)])
    expect(await screen.findByText('Wrong side')).toBeInTheDocument()
  })

  it.each([undefined, null])('says Not known when nobody has said (%s)', async (watched) => {
    nowStopped(stop({ watched }))
    await openPage([held(75)])
    expect(await screen.findByText('Not known')).toBeInTheDocument()
    // Asked again soon, as no event tells of it.
    nowStopped(stop())
    await waitFor(() => expect(screen.queryByText('Not known')).not.toBeInTheDocument())
    expect(screen.getByText('95.00')).toBeInTheDocument()
  })
})

describe('The position book', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  // An order from the page takes what is held before it from the last read, so
  // that it does not have to wait for the broker.
  it('is read again every 20 seconds while the page is open', async () => {
    const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))
    vi.useFakeTimers({ shouldAdvanceTime: true })
    await openPage([held(75)])
    const reads = trading.getPositions.mock.calls.length
    await pass(20_000)
    expect(trading.getPositions).toHaveBeenCalledTimes(reads + 1)
    await pass(20_000)
    expect(trading.getPositions).toHaveBeenCalledTimes(reads + 2)
  })

  it('is read again once a stop is gone because its position is flat', async () => {
    nowStopped(stop())
    await openPage([held(75)])
    await screen.findByText('95.00')
    const reads = trading.getPositions.mock.calls.length
    act(() => socket.tell('scalping_sl_update', { symbol: CE, cleared: false }))
    await pause()
    expect(trading.getPositions).toHaveBeenCalledTimes(reads)
    act(() => socket.tell('scalping_sl_update', { symbol: CE, cleared: true }))
    await waitFor(() => expect(trading.getPositions).toHaveBeenCalledTimes(reads + 1))
  })
})
