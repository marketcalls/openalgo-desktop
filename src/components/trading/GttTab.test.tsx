/**
 * The GTT tab under a host that can refuse: the trading dock passes its
 * replay lock, and neither a cancel nor a modify may reach the broker while
 * it says no. The order book page passes nothing and is unchanged. Also the
 * empty book, whose line must stay on screen at a phone's width.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { tradingApi } from '@/api/trading'
import { useThemeStore } from '@/stores/themeStore'
import { act, render, screen, userEvent, waitFor } from '@/test/test-utils'
import type { GttOrder } from '@/types/trading'
import GttTab from './GttTab'

vi.mock('@/api/trading', async () => {
  const actual = await vi.importActual<typeof import('@/api/trading')>('@/api/trading')
  return {
    ...actual,
    tradingApi: {
      ...actual.tradingApi,
      getGttOrderbook: vi.fn(),
      cancelGttOrder: vi.fn(),
      modifyGttOrder: vi.fn(),
    },
  }
})

vi.mock('@/utils/toast', () => ({
  showToast: { error: vi.fn(), success: vi.fn() },
}))

vi.mock('@/stores/authStore', () => ({
  useAuthStore: () => ({ apiKey: 'test-api-key', user: { broker: null } }),
}))

const getGttOrderbook = vi.mocked(tradingApi.getGttOrderbook)
const cancelGttOrder = vi.mocked(tradingApi.cancelGttOrder)
const modifyGttOrder = vi.mocked(tradingApi.modifyGttOrder)

const gtt: GttOrder = {
  trigger_id: 'T1',
  trigger_type: 'single',
  status: 'active',
  symbol: 'SBIN',
  exchange: 'NSE',
  trigger_prices: [800],
  last_price: 790,
  legs: [{ action: 'BUY', quantity: 10, price: 801, pricetype: 'LIMIT', product: 'CNC' }],
  created_at: '2026-09-04T09:30:00',
  expires_at: '2027-09-04T09:30:00',
}

describe('GttTab under a refusing host', () => {
  beforeEach(() => {
    getGttOrderbook.mockReset()
    cancelGttOrder.mockReset()
    getGttOrderbook.mockResolvedValue({ status: 'success', data: [gtt] } as never)
  })

  it('does not cancel while the host refuses', async () => {
    const refuse = vi.fn(() => true)
    render(<GttTab refuse={refuse} />)
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel GTT T1' }))
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel GTT' }))
    await waitFor(() => expect(refuse).toHaveBeenCalled())
    expect(cancelGttOrder).not.toHaveBeenCalled()
  })

  it('does not open the modify dialog while the host refuses', async () => {
    const refuse = vi.fn(() => true)
    render(<GttTab refuse={refuse} />)
    await userEvent.click(await screen.findByRole('button', { name: 'Modify GTT T1' }))
    expect(refuse).toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('cancels as before once the host allows it', async () => {
    cancelGttOrder.mockResolvedValue({ status: 'success', data: { trigger_id: 'T1' } } as never)
    render(<GttTab refuse={() => false} />)
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel GTT T1' }))
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel GTT' }))
    await waitFor(() => expect(cancelGttOrder).toHaveBeenCalledWith('T1'))
  })
})

describe('GttTab across a switch between Live and Analyzer', () => {
  beforeEach(() => {
    getGttOrderbook.mockReset()
    useThemeStore.setState({ appMode: 'live' })
  })

  it("never keeps one mode's triggers as the other's while the new book is read", async () => {
    let answer: (value: unknown) => void = () => {}
    getGttOrderbook
      .mockResolvedValueOnce({ status: 'success', data: [gtt] } as never)
      .mockReturnValueOnce(
        new Promise((resolve) => {
          answer = resolve
        }) as never
      )
    const onRows = vi.fn()
    render(<GttTab onRows={onRows} />)
    await screen.findByRole('button', { name: 'Cancel GTT T1' })

    act(() => useThemeStore.getState().setAppMode('analyzer'))
    expect(screen.queryByText('SBIN')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Cancel GTT T1' })).not.toBeInTheDocument()
    expect(onRows).toHaveBeenLastCalledWith(null)

    await act(async () => answer({ status: 'success', data: [{ ...gtt, symbol: 'INFY' }] }))
    expect(await screen.findByText('INFY')).toBeInTheDocument()
    expect(onRows).toHaveBeenLastCalledWith(1)
  })

  it('drops a book that was on its way when the mode changed', async () => {
    let late: (value: unknown) => void = () => {}
    getGttOrderbook
      .mockReturnValueOnce(
        new Promise((resolve) => {
          late = resolve
        }) as never
      )
      .mockResolvedValueOnce({ status: 'success', data: [] } as never)
    render(<GttTab />)
    await waitFor(() => expect(getGttOrderbook).toHaveBeenCalledTimes(1))

    act(() => useThemeStore.getState().setAppMode('analyzer'))
    await screen.findByText('No GTT orders')
    await act(async () => late({ status: 'success', data: [gtt] }))
    expect(screen.queryByText('SBIN')).not.toBeInTheDocument()
  })
})

describe('GttTab quantity of a coin', () => {
  beforeEach(() => {
    const coin = {
      ...gtt,
      symbol: 'CLUSDFUT',
      exchange: 'CRYPTO',
      legs: [{ ...gtt.legs[0], quantity: 0.5, product: 'NRML' }],
    }
    getGttOrderbook.mockReset()
    modifyGttOrder.mockReset()
    getGttOrderbook.mockResolvedValue({ status: 'success', data: [coin] } as never)
    modifyGttOrder.mockResolvedValue({ status: 'success', data: { trigger_id: 'T1' } } as never)
  })

  // The cleared field shows a 0, which stays in front of what is typed.
  async function changeTo(text: string) {
    render(<GttTab />)
    await userEvent.click(await screen.findByRole('button', { name: 'Modify GTT T1' }))
    const quantity = await screen.findByLabelText<HTMLInputElement>('Quantity')
    await userEvent.clear(quantity)
    await userEvent.type(quantity, text)
    return quantity
  }

  it('is kept as typed in analyzer mode', async () => {
    useThemeStore.setState({ appMode: 'analyzer' })
    const quantity = await changeTo('0.25')
    expect(Number(quantity.value)).toBe(0.25)
    expect(quantity.validity.valid).toBe(true)
  })

  it('is read as a whole number in live mode, as before', async () => {
    useThemeStore.setState({ appMode: 'live' })
    const quantity = await changeTo('3')
    expect([Number(quantity.value), quantity.step]).toEqual([3, '1'])
  })
})

describe('GttTab with an empty book', () => {
  beforeEach(() => {
    getGttOrderbook.mockReset()
    getGttOrderbook.mockResolvedValue({ status: 'success', data: [] } as never)
  })

  it('says the book is empty outside the table, which scrolls sideways on a phone', async () => {
    render(<GttTab />)
    const empty = await screen.findByText('No GTT orders')
    // Inside the twelve-column table the line is centred across its full
    // width and starts past the right edge of a 390 screen.
    expect(empty.closest('table')).toBeNull()
    expect(empty.closest('.overflow-x-auto')).toBeNull()
  })
})

// The CHANGELOG of 1.0.16 tells a trader with this on: a GTT placed at MARKET
// before it lies at Zerodha, Angel One and Fyers (BFO) as a LIMIT, for a buy
// even below its trigger, and the tab sends back what the book shows.
describe('Modify on a GTT that was sent as a protected LIMIT', () => {
  const resting: GttOrder = {
    ...gtt,
    trigger_prices: [110],
    legs: [{ action: 'BUY', quantity: 10, price: 101, pricetype: 'LIMIT', product: 'CNC' }],
  }

  beforeEach(() => {
    getGttOrderbook.mockReset()
    modifyGttOrder.mockReset()
    getGttOrderbook.mockResolvedValue({ status: 'success', data: [resting] } as never)
    modifyGttOrder.mockResolvedValue({ status: 'success' } as never)
  })

  it.each([
    ['keeps the old limit when only Save is pressed', null, 101],
    ['takes the limit that is typed', '111.1', 111.1],
  ])('%s', async (_, typed, price) => {
    render(<GttTab />)
    await userEvent.click(await screen.findByRole('button', { name: 'Modify GTT T1' }))
    const limit = await screen.findByLabelText('Limit Price')
    expect(limit).toHaveValue(101)
    if (typed) {
      await userEvent.clear(limit)
      await userEvent.type(limit, typed)
    }
    await userEvent.click(screen.getByRole('button', { name: /save/i }))
    await waitFor(() => expect(modifyGttOrder).toHaveBeenCalledTimes(1))
    expect(modifyGttOrder.mock.calls[0]?.[1]).toMatchObject({
      pricetype: 'LIMIT',
      price,
      triggerprice_sl: 110,
    })
  })
})
