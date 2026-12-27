/**
 * The scalping page on a real position book: a Live broker sends its average
 * price as text, every request says which mode the page showed, and a row's
 * Close is sent once while it has no answer.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useThemeStore } from '@/stores/themeStore'
import { act, fireEvent, render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import Scalping from './Scalping'

const CE = 'NIFTY28OCT2625000CE'
const PE = 'NIFTY28OCT2625000PE'
const STAY = { duration: Number.POSITIVE_INFINITY }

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

async function predefinedStop(points: string) {
  const box = screen.getByTitle('Auto stop-loss on every entry')
  await userEvent.click(within(box).getByRole('checkbox'))
  await userEvent.type(within(box).getByRole('spinbutton'), points)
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

describe('The mode a request is for', () => {
  const LIVE_NOW =
    'OpenAlgo is in Live mode now, and this page still showed Analyzer. Nothing was sent. Check the page and try again.'
  const ONE_CLICK_OFF = ' One-Click is off now. Turn it on again once you have checked the page.'
  const refusal = failure(409, { message: LIVE_NOW, mode: 'live' })

  it('is sent with a Close, and a refusal is shown and the page follows', async () => {
    useThemeStore.setState({ appMode: 'analyzer' })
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
    useThemeStore.setState({ appMode: 'analyzer' })
    await openPage()
    request.mockRejectedValue(refusal)
    await press(button)
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(LIVE_NOW + ONE_CLICK_OFF))
    expect(request).toHaveBeenCalledWith('analyze')
  })

  it('turns One-Click off when it was the wrong one, so the next key press is no order', async () => {
    useThemeStore.setState({ appMode: 'analyzer' })
    await openPage()
    scalping.placeOrder.mockRejectedValueOnce(refusal)
    fireEvent.keyDown(window, { key: 'ArrowUp' })
    await pause()
    // Meant for the sandbox like the first, and the page shows Live by now.
    expect(useThemeStore.getState().appMode).toBe('live')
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
    useThemeStore.setState({ appMode: 'analyzer' })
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
    useThemeStore.setState({ appMode: 'analyzer' })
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
    useThemeStore.setState({ appMode: 'analyzer' })
    await openPage()
    scalping.cancelAll.mockRejectedValue(refusal)
    fireEvent.keyDown(window, { key: 'F7' })
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(LIVE_NOW))
  })

  it('of an entry goes with its stop, and a stop that was not saved is told', async () => {
    await openPage()
    await predefinedStop('5')
    scalping.saveSL.mockRejectedValue(failure(409, { message: 'refused', mode: 'analyze' }))
    await press(/Buy Call/)
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        `Order placed in Live mode, but OpenAlgo is in Analyzer mode now, so its stop-loss was not saved. The position in ${CE} is not protected. Switch back to Live mode and set the stop-loss from the position's row.${ONE_CLICK_OFF}`,
        undefined,
        STAY
      )
    )
    expect(scalping.placeOrder.mock.calls[0][0]).toMatchObject({ mode: 'live' })
    expect(scalping.saveSL.mock.calls[0][0]).toMatchObject({ mode: 'live', initial_sl: 105 })
    expect(useThemeStore.getState().appMode).toBe('analyzer')
  })

  it('leaves a refusal of the sandbox itself to the message that tells of it already', async () => {
    useThemeStore.setState({ appMode: 'analyzer' })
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

describe('Close on a row', () => {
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
    scalping.getTracked.mockResolvedValue(
      ok([CE, PE].map((symbol) => ({ symbol, exchange: 'NFO', product: 'NRML' })))
    )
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
