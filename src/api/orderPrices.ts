/**
 * Desktop-only: the prices an open order was placed at.
 *
 * `/api/v1/orderbook` rounds prices to two decimals, as the web's does, and
 * its answer is part of the contract. A Modify sends the form's price back to
 * the broker, so on a finer tick the form has to start from the real one.
 */
import { webClient } from './client'

export interface OrderPrices {
  price: number
  trigger_price: number
}

export async function getOrderPrices(orderid: string): Promise<OrderPrices> {
  const response = await webClient.get<{ status: string; data?: OrderPrices }>('/order_prices', {
    params: { orderid },
  })
  const prices = response.data.data
  if (response.data.status !== 'success' || !prices) throw new Error('No prices for this order')
  return prices
}
