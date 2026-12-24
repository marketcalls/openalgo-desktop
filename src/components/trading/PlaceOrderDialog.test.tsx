/**
 * The order ticket the chart opens while One-Click is off. What is pinned:
 * the Lots box reads the lots the ticket carries (a 150-unit ticket on a
 * 75-lot contract is 2, not 1, and it places 150 either way); a caller's own
 * route takes the confirmed order instead of the bare API post; and the
 * dialog can be portalled into the caller, for a fullscreen pane.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { tradingApi } from '@/api/trading'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import { showToast } from '@/utils/toast'
import { lotsFor, PlaceOrderDialog } from './PlaceOrderDialog'

vi.mock('@/api/trading', async () => {
  const actual = await vi.importActual<typeof import('@/api/trading')>('@/api/trading')
  return {
    ...actual,
    tradingApi: { ...actual.tradingApi, placeOrder: vi.fn() },
  }
})

vi.mock('@/utils/toast', () => ({
  showToast: { error: vi.fn(), success: vi.fn() },
}))

// The key the auth store holds. Null is the state an in-app broker login left
// it in before it re-read the session (issue 2417).
let storedApiKey: string | null = 'test-api-key'

vi.mock('@/stores/authStore', () => ({
  useAuthStore: () => ({ apiKey: storedApiKey }),
}))

vi.mock('@/hooks/useLiveQuote', () => ({
  useLiveQuote: () => ({
    data: {
      ltp: 100,
      close: 99,
      change: 1,
      changePercent: 1.01,
      bidPrice: 99.95,
      askPrice: 100.05,
      bidSize: 10,
      askSize: 10,
      depth: undefined,
    },
    isLive: false,
    isConnected: false,
    isLoading: false,
    isPaused: false,
    isFallbackMode: false,
    dataSource: 'none',
    refresh: async () => {},
  }),
}))

const placeOrder = vi.mocked(tradingApi.placeOrder)

const nifty = {
  open: true,
  onOpenChange: () => {},
  symbol: 'NIFTY28MAR2420800CE',
  exchange: 'NFO',
  action: 'BUY' as const,
  quantity: 150,
  lotSize: 75,
  tickSize: 0.05,
  product: 'NRML' as const,
  priceType: 'MARKET' as const,
  strategy: 'chart-trading',
}

describe('lotsFor', () => {
  it('reads the lot count out of a quantity in units', () => {
    expect(lotsFor(150, 75)).toBe(2)
    expect(lotsFor(75, 75)).toBe(1)
    expect(lotsFor(1, 1)).toBe(1)
  })

  it('is one lot when nothing was supplied, as the option chain relies on', () => {
    expect(lotsFor(undefined, 75)).toBe(1)
    expect(lotsFor(150, 0)).toBe(1)
  })
})

describe('PlaceOrderDialog', () => {
  beforeEach(() => {
    placeOrder.mockReset()
    storedApiKey = 'test-api-key'
  })

  it('lets the chart route place without a key in the auth store', async () => {
    storedApiKey = null
    const place = vi.fn(async () => ({ orderId: 'ORD-3' }))
    const onSuccess = vi.fn()
    render(<PlaceOrderDialog {...nifty} place={place} onSuccess={onSuccess} />)
    const button = screen.getByRole('button', { name: 'Place BUY Order' })
    expect(button).toBeEnabled()
    await userEvent.click(button)
    await waitFor(() => expect(onSuccess).toHaveBeenCalledWith('ORD-3'))
  })

  it('keeps the API post disabled without a key in the auth store', () => {
    storedApiKey = null
    render(<PlaceOrderDialog {...nifty} />)
    expect(screen.getByRole('button', { name: 'Place BUY Order' })).toBeDisabled()
  })

  it('shows the lots a units quantity stands for, over the same total', () => {
    render(<PlaceOrderDialog {...nifty} />)
    expect(screen.getByRole('spinbutton')).toHaveValue(2)
    expect(screen.getByText('Total qty: 150')).toBeInTheDocument()
  })

  it('sends the confirmed order through the caller route and never the API', async () => {
    const place = vi.fn(async () => ({ orderId: 'ORD-1' }))
    const onSuccess = vi.fn()
    render(<PlaceOrderDialog {...nifty} place={place} onSuccess={onSuccess} />)
    await userEvent.click(screen.getByRole('button', { name: 'Place BUY Order' }))
    await waitFor(() => expect(onSuccess).toHaveBeenCalledWith('ORD-1'))
    expect(place).toHaveBeenCalledWith({
      symbol: 'NIFTY28MAR2420800CE',
      exchange: 'NFO',
      action: 'BUY',
      quantity: 150,
      pricetype: 'MARKET',
      product: 'NRML',
    })
    expect(placeOrder).not.toHaveBeenCalled()
  })

  it('shows the route refusal and keeps the ticket open', async () => {
    const reason = 'caller expects live mode but the OpenAlgo server is in analyzer mode'
    const place = vi.fn(async () => {
      throw new Error(reason)
    })
    const onError = vi.fn()
    const onOpenChange = vi.fn()
    render(
      <PlaceOrderDialog {...nifty} place={place} onError={onError} onOpenChange={onOpenChange} />
    )
    await userEvent.click(screen.getByRole('button', { name: 'Place BUY Order' }))
    await waitFor(() => expect(onError).toHaveBeenCalledWith(reason))
    expect(showToast.error).toHaveBeenCalledWith(reason, 'orders')
    expect(onOpenChange).not.toHaveBeenCalled()
    expect(placeOrder).not.toHaveBeenCalled()
  })

  it('posts through the API with the key and strategy when no route is given', async () => {
    placeOrder.mockResolvedValue({ status: 'success', orderid: 'ORD-2' } as never)
    const onSuccess = vi.fn()
    render(<PlaceOrderDialog {...nifty} onSuccess={onSuccess} />)
    await userEvent.click(screen.getByRole('button', { name: 'Place BUY Order' }))
    await waitFor(() => expect(onSuccess).toHaveBeenCalledWith('ORD-2'))
    expect(placeOrder).toHaveBeenCalledWith(
      expect.objectContaining({
        apikey: 'test-api-key',
        strategy: 'chart-trading',
        quantity: 150,
      })
    )
  })

  it('keeps a price on a tick finer than two decimals', async () => {
    const place = vi.fn(async () => ({ orderId: 'ORD-4' }))
    render(
      <PlaceOrderDialog
        {...nifty}
        symbol="DOGEINR"
        exchange="CRYPTO"
        quantity={1}
        lotSize={1}
        tickSize={0.00001}
        priceType="LIMIT"
        price={0.08123}
        place={place}
      />
    )
    const user = userEvent.setup()
    const price = screen.getAllByRole('spinbutton')[1]
    await user.click(price)
    await user.tab()
    expect(price).toHaveValue(0.08123)
    await user.click(screen.getByRole('button', { name: '+' }))
    expect(price).toHaveValue(0.08124)
    await user.click(screen.getByRole('button', { name: 'Place BUY Order' }))
    await waitFor(() =>
      expect(place).toHaveBeenCalledWith(expect.objectContaining({ price: 0.08124 }))
    )
  })

  it('takes a size below one where the lot is a fraction', async () => {
    const place = vi.fn(async () => ({ orderId: 'ORD-5' }))
    render(
      <PlaceOrderDialog
        {...nifty}
        symbol="BTCUSDFUT"
        exchange="CRYPTO"
        quantity={0.001}
        lotSize={0.001}
        tickSize={0.1}
        place={place}
      />
    )
    const user = userEvent.setup()
    const quantity = screen.getByRole('spinbutton', { name: 'Quantity' })
    expect(quantity).toHaveValue(0.001)
    await user.clear(quantity)
    await user.type(quantity, '0.0052')
    expect(quantity).toHaveValue(0.0052)
    await user.click(screen.getByRole('button', { name: 'Place BUY Order' }))
    await waitFor(() =>
      expect(place).toHaveBeenCalledWith(expect.objectContaining({ quantity: 0.005 }))
    )
  })

  it('shows the product a crypto order is sent with, and sends the one picked', async () => {
    const place = vi.fn(async () => ({ orderId: 'ORD-6' }))
    render(
      <PlaceOrderDialog
        {...nifty}
        symbol="BTCUSDFUT"
        exchange="CRYPTO"
        action="SELL"
        quantity={1}
        lotSize={1}
        product="NRML"
        place={place}
      />
    )
    const user = userEvent.setup()
    const product = screen.getByRole('combobox', { name: 'Product' })
    expect(product).toHaveTextContent('NRML')
    await user.click(product)
    // Nothing squares a crypto position off, so MIS is not called Intraday here.
    expect(screen.queryByText('Intraday')).not.toBeInTheDocument()
    await user.click(await screen.findByRole('option', { name: 'MIS' }))
    await user.click(screen.getByRole('button', { name: 'Place SELL Order' }))
    await waitFor(() =>
      expect(place).toHaveBeenCalledWith(expect.objectContaining({ product: 'MIS' }))
    )
  })

  it('renders inside the container it is given', () => {
    const host = document.createElement('div')
    host.id = 'fullscreen-pane'
    document.body.appendChild(host)
    try {
      render(<PlaceOrderDialog {...nifty} container={host} />)
      expect(host.querySelector('[role="dialog"]')).not.toBeNull()
    } finally {
      host.remove()
    }
  })
})
