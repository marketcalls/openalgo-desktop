import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  closeAllPositionsAndTell,
  closePositionAndTell,
  onSymbols,
  tellOversizedStops,
  tellRestingStops,
} from './restingStops'

const fake = vi.hoisted(() => ({
  api: {
    closePosition: vi.fn(),
    closeAllPositions: vi.fn(),
    getOrders: vi.fn(),
    getPositions: vi.fn(),
  },
  /** What the server says the mode is; null without an answer. */
  serverMode: vi.fn(),
  warning: vi.fn(),
  auth: { apiKey: 'test-key' as string | null },
  theme: { appMode: 'live' },
}))
vi.mock('@/api/trading', () => ({ tradingApi: fake.api }))
vi.mock('@/lib/serverMode', () => ({ readServerMode: fake.serverMode }))
vi.mock('@/utils/toast', () => ({ showToast: { warning: fake.warning } }))
vi.mock('@/stores/authStore', () => ({ useAuthStore: { getState: () => fake.auth } }))
vi.mock('@/stores/themeStore', () => ({ useThemeStore: { getState: () => fake.theme } }))

const SBIN = { symbol: 'SBIN', exchange: 'NSE', product: 'MIS' }
/** A stop resting under a long SBIN, as the order book sends it. */
const STOP = {
  ...SBIN,
  orderid: '1',
  action: 'SELL',
  quantity: 100,
  price: 0,
  trigger_price: 795.5,
  pricetype: 'SL-M',
  order_status: 'trigger pending',
  timestamp: '',
}
const book = (...orders: object[]) =>
  fake.api.getOrders.mockResolvedValue({ status: 'success', data: { orders } })
/** The sandbox's books, for a close in the sandbox. */
const sandbox = (orders: object[], positions: object[]) => {
  fake.serverMode.mockResolvedValue('analyzer')
  const answer = { status: 'success', mode: 'analyze' }
  fake.api.getOrders.mockResolvedValue({ ...answer, data: { orders } })
  fake.api.getPositions.mockResolvedValue({ ...answer, data: positions })
}
/** A row of the position book, as a page has it when Close All is pressed. */
const held = (symbol: string, exchange = 'NSE', quantity = 100) => ({
  symbol,
  exchange,
  product: 'MIS',
  quantity,
})
const SBIN_HELD = held('SBIN')
/** Let the book be read and judged. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0))
const said = () => fake.warning.mock.calls.map((c) => `${c[0]} ${c[2]?.description ?? ''}`)

beforeEach(() => {
  vi.clearAllMocks()
  vi.useRealTimers()
  fake.auth.apiKey = 'test-key'
  fake.theme.appMode = 'live'
  fake.serverMode.mockResolvedValue('live')
  fake.api.closePosition.mockResolvedValue({ status: 'success' })
  fake.api.closeAllPositions.mockResolvedValue({ status: 'success' })
  book()
})

describe('the stop orders a closed position leaves behind', () => {
  it('names the stop, what it can do and where to cancel it', async () => {
    book(STOP)
    await closePositionAndTell(SBIN)
    await settle()
    expect(fake.api.closePosition).toHaveBeenCalledWith('SBIN', 'NSE', 'MIS', undefined)
    expect(said()).toEqual([
      'A stop order is still open on SBIN (NSE). SELL 100 MIS, trigger 795.5. If it triggers while you hold no position, it opens a new one. Cancel it in the order book if you do not want that.',
    ])
    // Longer than a passing toast, and not one a category switch hides.
    expect(fake.warning.mock.calls[0][1]).toBeUndefined()
    expect(fake.warning.mock.calls[0][2].duration).toBeGreaterThanOrEqual(15_000)
  })

  it('says nothing when no stop is left on the symbol', async () => {
    book(
      { ...STOP, order_status: 'complete' },
      { ...STOP, order_status: 'cancelled' },
      { ...STOP, order_status: 'rejected' },
      { ...STOP, pricetype: 'LIMIT', order_status: 'open' },
      { ...STOP, symbol: 'SBILIFE' },
      { ...STOP, exchange: 'BSE' }
    )
    await closePositionAndTell(SBIN)
    await settle()
    expect(fake.api.getOrders).toHaveBeenCalledWith('test-key')
    expect(said()).toEqual([])
  })

  it.each(['open', 'pending', 'trigger pending', 'partially filled'])(
    'counts a stop that is %s as open, whatever its product',
    async (order_status) => {
      book({ ...STOP, order_status, pricetype: 'SL', product: 'NRML' })
      await closePositionAndTell(SBIN)
      await settle()
      expect(said()).toHaveLength(1)
      expect(said()[0]).toContain('SELL 100 NRML')
    }
  )

  it('tells once for a close all, naming five and counting the rest', async () => {
    const symbols = 'ABCDEFG'.split('')
    book(...symbols.map((symbol) => ({ ...STOP, symbol })))
    await closeAllPositionsAndTell(symbols.map((symbol) => held(symbol)))
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(
      /^7 stop orders are still open\. A \(NSE\) SELL 100 MIS, trigger 795\.5; B /
    )
    expect(said()[0]).toContain('; and 2 more.')
    expect(said()[0]).not.toContain('F (NSE)')
  })

  it('leaves out the stops of positions a close all could not close', async () => {
    const refused = {
      response: {
        data: {
          message:
            '1 position(s) could not be squared off and are still open: BANKNIFTY28JAN27FUT (NFO): Market closed',
        },
      },
    }
    fake.api.closeAllPositions.mockRejectedValue(refused)
    book(
      { ...STOP, symbol: 'BANKNIFTY28JAN27FUT', exchange: 'NFO' },
      { ...STOP, symbol: 'NIFTY28JAN27FUT', exchange: 'NFO' }
    )
    const rows = [held('BANKNIFTY28JAN27FUT', 'NFO', -30), held('NIFTY28JAN27FUT', 'NFO')]
    await expect(closeAllPositionsAndTell(rows)).rejects.toBe(refused)
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^A stop order is still open on NIFTY28JAN27FUT \(NFO\)\./)
  })

  // The scalping terminal answers for a position with a stop, in its own words.
  it.each([
    'NIFTY06OCT2622000CE: 65 is still open. The order was refused: No margin.',
    'The exit for NIFTY06OCT2622000CE has filled and the position book has not caught up yet.',
    '1 position(s) could not be squared off and are still open: X (NFO): No margin. NIFTY06OCT2622000CE (NFO): The position book could not be read.',
  ])('tells of the other stops when it is the terminal that names one: %s', async (message) => {
    const refused = { response: { data: { message } } }
    fake.api.closeAllPositions.mockRejectedValue(refused)
    book(
      { ...STOP, symbol: 'NIFTY06OCT2622000CE', exchange: 'NFO' },
      { ...STOP, symbol: 'NIFTY06OCT2622000PE', exchange: 'NFO' }
    )
    const rows = [held('NIFTY06OCT2622000CE', 'NFO'), held('NIFTY06OCT2622000PE', 'NFO')]
    await expect(closeAllPositionsAndTell(rows)).rejects.toBe(refused)
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^A stop order is still open on NIFTY06OCT2622000PE \(NFO\)\./)
  })

  it('tells of them when only some exchanges could not be read', async () => {
    const message = 'Samco did not return all positions of BFO, so others may still be open there.'
    fake.api.closeAllPositions.mockRejectedValue({ response: { data: { message } } })
    book(STOP)
    await expect(closeAllPositionsAndTell([SBIN_HELD])).rejects.toBeDefined()
    await settle()
    expect(said()).toHaveLength(1)
  })

  it('says nothing when a close all sent nothing at all', async () => {
    const message = 'The orders sent earlier could not be read. Nothing was sent.'
    fake.api.closeAllPositions.mockRejectedValue({ response: { data: { message } } })
    book(STOP)
    await expect(closeAllPositionsAndTell([SBIN_HELD])).rejects.toBeDefined()
    await settle()
    expect(said()).toEqual([])
  })

  it('does not take a symbol for another one that it is a part of', async () => {
    const message = 'NIFTYBEES (NSE): 65 is still open. SBIN (BSE): No answer.'
    fake.api.closeAllPositions.mockRejectedValue({ response: { data: { message } } })
    book({ ...STOP, symbol: 'NIFTY' }, STOP)
    const rows = [held('NIFTYBEES'), held('NIFTY'), SBIN_HELD, held('SBIN', 'BSE')]
    await expect(closeAllPositionsAndTell(rows)).rejects.toBeDefined()
    await settle()
    expect(said()[0]).toMatch(/^2 stop orders are still open\. NIFTY \(NSE\).*SBIN \(NSE\)/)
  })

  it.each(['cancelled amo', 'canceled by user', 'rejected by exchange', 'expired today'])(
    'does not count a stop that is %s',
    async (order_status) => {
      book({ ...STOP, order_status })
      await closePositionAndTell(SBIN)
      await settle()
      expect(said()).toEqual([])
    }
  )

  it.each(['cancel pending', 'cancellation requested', 'a status of the broker'])(
    'counts a stop that is %s: it can still trigger',
    async (order_status) => {
      book({ ...STOP, order_status })
      await closePositionAndTell(SBIN)
      await settle()
      expect(said()).toHaveLength(1)
    }
  )

  it('sends the mode of the position on screen, and looks at the stops of that mode', async () => {
    // A switch since does not matter: the server would have refused the close in the other mode.
    sandbox([STOP], [held('SBIN', 'NSE', 0)])
    fake.serverMode.mockResolvedValue('live')
    await closePositionAndTell(SBIN, 'sandbox')
    await closeAllPositionsAndTell([SBIN_HELD], 'sandbox')
    await settle()
    expect(fake.api.closePosition).toHaveBeenCalledWith('SBIN', 'NSE', 'MIS', 'sandbox')
    expect(fake.api.closeAllPositions).toHaveBeenCalledWith('sandbox')
    expect(fake.serverMode).not.toHaveBeenCalled()
    expect(said()).toHaveLength(2)
    expect(said()[0]).toMatch(/^A stop order is still open on SBIN/)
  })

  it('says of a delivery stop that it sells from the holdings, not that it opens one', async () => {
    const delivery = { ...STOP, product: 'CNC' }
    book(delivery)
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()[0]).toBe(
      'A stop order is still open on SBIN (NSE). SELL 100 CNC, trigger 795.5. If it triggers, it sells from your holdings, if you have any. Cancel it in the order book if you do not want that.'
    )
    book(STOP, delivery)
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()[1]).toContain(
      'it opens a new one; a CNC SELL sells from your holdings instead, if you have any.'
    )
  })

  it('says of a carried derivative stop under CNC that it opens a position', async () => {
    const future = { symbol: 'NIFTY28OCT26FUT', exchange: 'NFO', product: 'CNC' }
    book({ ...STOP, ...future })
    await closePositionAndTell(future)
    await settle()
    expect(said()[0]).toContain('while you hold no position, it opens a new one.')
    expect(said()[0]).not.toContain('holdings')
    // A coin that is owned is sold from what is owned, as shares are.
    const coin = { symbol: 'BTCINR', exchange: 'CRYPTO', product: 'CNC' }
    book({ ...STOP, ...coin })
    await closePositionAndTell(coin)
    await settle()
    expect(said()[1]).toContain('it sells from your holdings, if you have any.')
  })

  it('names after a close all only the stops on what was open', async () => {
    book(
      STOP,
      // An entry for a breakout, a stop under holdings, the same share elsewhere.
      { ...STOP, symbol: 'RELIANCE', action: 'BUY', trigger_price: 3100 },
      { ...STOP, symbol: 'INFY', product: 'CNC' },
      { ...STOP, exchange: 'BSE' }
    )
    await closeAllPositionsAndTell([SBIN_HELD, held('RELIANCE', 'NSE', 0)])
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^A stop order is still open on SBIN \(NSE\)\. SELL 100 MIS/)
  })

  it('leaves out what a close all in the sandbox did not close', async () => {
    // Its answer is "success" also when a close waits for a price or failed.
    const message = 'Closed 1 positions (1 close order waiting for a price)'
    fake.api.closeAllPositions.mockResolvedValue({ status: 'success', message })
    sandbox([STOP, { ...STOP, symbol: 'INFY' }], [SBIN_HELD, held('INFY', 'NSE', 0)])
    await closeAllPositionsAndTell([SBIN_HELD, held('INFY')])
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^A stop order is still open on INFY \(NSE\)\./)
  })

  it('takes the exchange of a scalping close from what the terminal held', async () => {
    book(STOP, { ...STOP, exchange: 'BSE' }, { ...STOP, symbol: 'INFY' })
    await tellRestingStops(onSymbols(['SBIN'], [SBIN_HELD]), 'live')
    expect(said()[0]).toMatch(/^A stop order is still open on SBIN \(NSE\)\./)
    // Unknown to the page: on any exchange, rather than on none.
    await tellRestingStops(onSymbols(['SBIN'], [held('INFY')]), 'live')
    expect(said()[1]).toMatch(/^2 stop orders are still open\. SBIN \(NSE\) .*; SBIN \(BSE\) /)
  })

  it('stays silent, and leaves the book alone, when the close was refused', async () => {
    book(STOP)
    fake.api.closePosition.mockResolvedValue({ status: 'error', message: 'No open position' })
    await closePositionAndTell(SBIN)
    fake.api.closeAllPositions.mockRejectedValue(new Error('Network Error'))
    await expect(closeAllPositionsAndTell([SBIN_HELD])).rejects.toThrow('Network Error')
    await settle()
    expect(fake.api.getOrders).not.toHaveBeenCalled()
    expect(said()).toEqual([])
  })
})

describe('an order book that cannot be read', () => {
  const UNCHECKED =
    'Open stop orders could not be checked. A stop left open after its position is closed can open a new position. Look at the order book.'

  it.each([
    ['fails', () => fake.api.getOrders.mockRejectedValue(new Error('down'))],
    ['is refused', () => fake.api.getOrders.mockResolvedValue({ status: 'error' })],
    ['has no orders in it', () => fake.api.getOrders.mockResolvedValue({ status: 'success' })],
    ['needs a key that is not loaded', () => (fake.auth.apiKey = null)],
  ])('is said when the read %s', async (_, arrange) => {
    arrange()
    expect(await closePositionAndTell(SBIN)).toEqual({ status: 'success' })
    await settle()
    expect(said()).toEqual([UNCHECKED])
  })

  it('is said when no answer comes, and never holds the close up', async () => {
    vi.useFakeTimers()
    fake.api.getOrders.mockReturnValue(new Promise(() => {}))
    expect(await closePositionAndTell(SBIN)).toEqual({ status: 'success' })
    expect(said()).toEqual([])
    await vi.advanceTimersByTimeAsync(15_000)
    expect(said()).toEqual([UNCHECKED])
  })

  it('is said when the mode was switched after the close, either way', async () => {
    book(STOP)
    fake.serverMode.mockResolvedValue('analyzer')
    await closePositionAndTell(SBIN)
    await settle()
    sandbox([STOP], [])
    fake.serverMode.mockResolvedValue('live')
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()).toEqual([UNCHECKED, UNCHECKED])
  })

  it("goes by the server's mode where the page still shows the other one", async () => {
    sandbox([STOP], [])
    expect(fake.theme.appMode).toBe('live')
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^A stop order is still open on SBIN \(NSE\)\./)
    // The page's own copy stands when the server does not say.
    fake.serverMode.mockResolvedValue(null)
    fake.theme.appMode = 'analyzer'
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()[1]).toBe(said()[0])
  })

  it("is said when the sandbox's positions cannot be read", async () => {
    sandbox([STOP], [])
    fake.api.getPositions.mockRejectedValue(new Error('down'))
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()).toEqual([UNCHECKED])
  })
})

describe('half of a position closed', () => {
  const LONG = held('SBIN')

  it('tells of a stop for more than what is left', async () => {
    book(STOP)
    await tellOversizedStops(LONG, 50, 'live')
    expect(said()).toEqual([
      'The stop order on SBIN (NSE) is larger than your position now. SELL 100 MIS, trigger 795.5. 50 stay open. What is above that opens a new position the other way when it triggers. Lower the quantity or cancel it in the order book.',
    ])
  })

  it('counts two stops together, and only those that exit this position', async () => {
    const half = { ...STOP, quantity: 50 }
    book(half, { ...half, trigger_price: 790 })
    await tellOversizedStops(LONG, 50, 'live')
    expect(said()[0]).toMatch(/^The stop orders on SBIN \(NSE\) are larger .* 50 stay open\./)
    book(
      half,
      { ...STOP, action: 'BUY' },
      { ...STOP, product: 'CNC' },
      { ...STOP, exchange: 'BSE' }
    )
    await tellOversizedStops(LONG, 50, 'live')
    expect(said()).toHaveLength(1)
  })

  it('goes by what the sandbox still holds, also when the half waits for a price', async () => {
    sandbox([STOP], [held('SBIN')])
    await tellOversizedStops(LONG, 50, 'analyzer')
    expect(said()).toEqual([])
    sandbox([STOP], [held('SBIN', 'NSE', 50)])
    await tellOversizedStops(LONG, 50, 'analyzer')
    expect(said()[0]).toContain('50 stay open')
  })
})
