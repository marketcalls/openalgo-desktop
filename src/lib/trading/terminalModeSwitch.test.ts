/**
 * The chart's position line after a switch between Live and Analyzer.
 *
 * The line has a close button that places a market order in the mode the page
 * is in now. A sandbox position still drawn after a switch to Live would be
 * closed with a real order, so an answer from the old mode is never drawn and
 * a position is only ever closed in the mode it was read in.
 */
import type { Bar, SeriesApi } from 'openalgo-charts'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { type SymbolView, TradingTerminal } from './terminal'

const tellRestingStops = vi.hoisted(() => vi.fn())
vi.mock('./restingStops', async (real) => ({
  ...(await real<typeof import('./restingStops')>()),
  tellRestingStops,
}))

type State = {
  price: SeriesApi
  sym: SymbolView
  interval: string
  rawBars: Bar[]
  position: { net: number } | null
  posLine: unknown
  orderLines: Map<string, unknown>
  trade: unknown
  api(endpoint: string): Promise<unknown>
  buildChart(): void
  pollBook(): Promise<void>
  exitPosition(): Promise<void>
}

const HELD = {
  symbol: 'SBIN',
  exchange: 'NSE',
  product: 'MIS',
  quantity: 100,
  average_price: 800,
}
const ORDER = {
  id: '1',
  symbol: 'SBIN',
  exchange: 'NSE',
  status: 'working',
  side: 'BUY',
  type: 'LIMIT',
  price: 790,
  qty: 10,
}

const terminals: TradingTerminal[] = []

beforeEach(() => {
  tellRestingStops.mockClear()
  localStorage.clear()
  const context = new Proxy(
    {
      measureText: (text: string) => ({ width: text.length * 7 }),
      createLinearGradient: () => ({ addColorStop() {} }),
      getImageData: () => ({ data: new Uint8ClampedArray([0, 0, 0, 255]) }),
    },
    { get: (target, key) => target[key as keyof typeof target] ?? (() => {}) }
  )
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    context as unknown as CanvasRenderingContext2D
  )
})

afterEach(() => {
  for (const terminal of terminals.splice(0)) terminal.destroy()
  vi.restoreAllMocks()
})

/** A chart on SBIN in Analyzer mode, its books answered by the test. */
function mount() {
  const theme = { mode: 'dark' as const, appMode: 'analyzer' as 'analyzer' | 'live' }
  const toasts: string[] = []
  const terminal = new TradingTerminal({
    apiKey: 'test',
    wsUrl: 'ws://test.invalid',
    container: document.createElement('div'),
    legendEl: document.createElement('div'),
    getTheme: () => theme,
    callbacks: {
      onReady() {},
      onToast: (msg: string) => toasts.push(msg),
      onWsState() {},
      onSymbolLoaded() {},
      onLtp() {},
    },
  })
  terminals.push(terminal)
  const state = terminal as unknown as State
  state.sym = { symbol: 'SBIN', exchange: 'NSE', name: 'SBIN', tick: 0.05 } as unknown as SymbolView
  state.interval = '5m'
  state.rawBars = [1, 2, 3].map((n) => ({
    time: n * 300,
    open: 800,
    high: 801,
    low: 799,
    close: 800,
    volume: 1,
  }))
  const books = {
    orders: vi.fn(async (): Promise<unknown[]> => []),
    positions: vi.fn(async (): Promise<{ data: unknown[] }> => ({ data: [] })),
    place: vi.fn(async (_order: Record<string, unknown>) => ({ orderId: '9' })),
  }
  state.trade = { getOrders: books.orders, place: books.place }
  vi.spyOn(state, 'api').mockImplementation(books.positions)
  state.buildChart()
  return { terminal, state, theme, toasts, books }
}

function later<T>() {
  let answer!: (value: T) => void
  const promise = new Promise<T>((resolve) => {
    answer = resolve
  })
  return { promise, answer }
}

describe('the chart after a switch between Live and Analyzer', () => {
  it('closes a position in the mode it was read in', async () => {
    const { state, books } = mount()
    books.positions.mockResolvedValue({ data: [HELD] })
    await state.pollBook()
    await state.exitPosition()
    expect(books.place).toHaveBeenCalledTimes(1)
    expect(books.place.mock.calls[0][0]).toMatchObject({
      side: 'SELL',
      qty: 100,
      mode: 'analyzer',
    })
    // Desktop (#253): and tells of the stops still open on the symbol.
    expect(tellRestingStops).toHaveBeenCalledWith(expect.any(Function), 'analyzer')
    const onClosed = tellRestingStops.mock.calls[0][0]
    expect(onClosed({ symbol: 'SBIN', exchange: 'NSE' })).toBe(true)
    expect(onClosed({ symbol: 'SBIN', exchange: 'BSE' })).toBe(false)
  })

  it('tells of no stops when the close was not sent', async () => {
    const { state, books } = mount()
    books.positions.mockResolvedValue({ data: [HELD] })
    await state.pollBook()
    books.place.mockRejectedValue(new Error('refused'))
    await state.exitPosition()
    expect(tellRestingStops).not.toHaveBeenCalled()
  })

  it("does not draw the old mode's position when its answer arrives late", async () => {
    const { terminal, state, theme, books } = mount()
    await vi.waitFor(() => expect(books.positions).toHaveBeenCalledTimes(1))
    const slow = later<{ data: unknown[] }>()
    books.positions.mockReturnValueOnce(slow.promise)
    const reading = state.pollBook()
    await vi.waitFor(() => expect(books.positions).toHaveBeenCalledTimes(2))

    theme.appMode = 'live'
    terminal.applyTheme()
    // The new mode's empty book is read and drawn first, so nothing after the
    // old answer would take its line off again until the next poll.
    await vi.waitFor(() => expect(books.positions).toHaveBeenCalledTimes(3))
    await new Promise((resolve) => setTimeout(resolve, 0))
    slow.answer({ data: [HELD] })
    await reading

    expect(state.position).toBeNull()
    expect(state.posLine).toBeNull()
    await state.exitPosition()
    expect(books.place).not.toHaveBeenCalled()
  })

  it("does not draw the old mode's orders when their answer arrives late", async () => {
    const { terminal, state, theme, books } = mount()
    const slow = later<unknown[]>()
    books.orders.mockReturnValueOnce(slow.promise)
    const reading = state.pollBook()

    theme.appMode = 'live'
    terminal.applyTheme()
    await vi.waitFor(() => expect(books.positions).toHaveBeenCalled())
    await new Promise((resolve) => setTimeout(resolve, 0))
    slow.answer([ORDER])
    await reading
    expect(state.orderLines.size).toBe(0)
  })

  it('sends nothing for a position of the other mode, and says so', async () => {
    const { state, theme, toasts, books } = mount()
    books.positions.mockResolvedValueOnce({ data: [HELD] })
    await vi.waitFor(() => expect(books.positions).toHaveBeenCalled())
    books.positions.mockResolvedValueOnce({ data: [HELD] })
    await state.pollBook()
    expect(state.position).not.toBeNull()

    // The page is in Live now and the chart has not been rebuilt yet.
    theme.appMode = 'live'
    await state.exitPosition()
    expect(books.place).not.toHaveBeenCalled()
    expect(state.position).toBeNull()
    expect(toasts.at(-1)).toContain('nothing was closed')
  })
})
