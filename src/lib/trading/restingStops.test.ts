import { beforeEach, describe, expect, it, vi } from 'vitest'
import { closeAllPositionsAndTell, closePositionAndTell } from './restingStops'

const fake = vi.hoisted(() => ({
  api: { closePosition: vi.fn(), closeAllPositions: vi.fn(), getOrders: vi.fn() },
  warning: vi.fn(),
  auth: { apiKey: 'test-key' as string | null },
  theme: { appMode: 'live' },
}))
vi.mock('@/api/trading', () => ({ tradingApi: fake.api }))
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
/** Let the book be read and judged. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0))
const said = () => fake.warning.mock.calls.map((c) => `${c[0]} ${c[2]?.description ?? ''}`)

beforeEach(() => {
  vi.clearAllMocks()
  vi.useRealTimers()
  fake.auth.apiKey = 'test-key'
  fake.theme.appMode = 'live'
  fake.api.closePosition.mockResolvedValue({ status: 'success' })
  fake.api.closeAllPositions.mockResolvedValue({ status: 'success' })
  book()
})

describe('the stop orders a closed position leaves behind', () => {
  it('names the stop, what it can do and where to cancel it', async () => {
    book(STOP)
    await closePositionAndTell(SBIN)
    await settle()
    expect(fake.api.closePosition).toHaveBeenCalledWith('SBIN', 'NSE', 'MIS')
    expect(said()).toEqual([
      'A stop order is still open on SBIN. SELL 100 MIS, trigger 795.5. If it triggers while you hold no position, it opens a new one. Cancel it in the order book if you do not want that.',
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
    book(...'ABCDEFG'.split('').map((symbol) => ({ ...STOP, symbol })))
    await closeAllPositionsAndTell()
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^7 stop orders are still open\. A SELL 100 MIS, trigger 795\.5; B /)
    expect(said()[0]).toContain('; and 2 more.')
    expect(said()[0]).not.toContain('F SELL')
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
    await expect(closeAllPositionsAndTell()).rejects.toBe(refused)
    await settle()
    expect(said()).toHaveLength(1)
    expect(said()[0]).toMatch(/^A stop order is still open on NIFTY28JAN27FUT\./)
  })

  it('stays silent, and leaves the book alone, when the close was refused', async () => {
    book(STOP)
    fake.api.closePosition.mockResolvedValue({ status: 'error', message: 'No open position' })
    await closePositionAndTell(SBIN)
    fake.api.closeAllPositions.mockRejectedValue(new Error('Network Error'))
    await expect(closeAllPositionsAndTell()).rejects.toThrow('Network Error')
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

  it('is said when the mode was switched before the read, either way', async () => {
    book(STOP)
    fake.theme.appMode = 'analyzer'
    await closePositionAndTell(SBIN)
    await settle()
    fake.api.getOrders.mockResolvedValue({
      status: 'success',
      mode: 'analyze',
      data: { orders: [STOP] },
    })
    fake.theme.appMode = 'live'
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()).toEqual([UNCHECKED, UNCHECKED])
    // The sandbox's own book, for a close in the sandbox.
    fake.theme.appMode = 'analyzer'
    await closePositionAndTell(SBIN)
    await settle()
    expect(said()[2]).toMatch(/^A stop order is still open on SBIN\./)
  })
})
