import { useState } from 'react'
import { getOrderPrices, type OrderPrices } from '@/api/orderPrices'
import type { Order } from '@/types/trading'
import { useRequestGeneration } from './useRequestGeneration'

/** Segments whose ticks can be finer than the order book's two decimals. */
const FINE_TICK_EXCHANGES = new Set(['CRYPTO', 'CDS', 'BCD'])

export const hasFineTicks = (exchange: string | undefined) =>
  FINE_TICK_EXCHANGES.has((exchange ?? '').toUpperCase())

/** Whether the prices in the Modify form are the ones the order carries. */
export type PriceReading = 'exact' | 'loading' | 'failed'

/**
 * The order's own prices for the Modify form (desktop only). The order book
 * shows two decimals; sending those back moved a currency or crypto order
 * whose trader changed only its quantity.
 */
export function useExactOrderPrices(apply: (prices: OrderPrices) => void) {
  const requests = useRequestGeneration()
  const [reading, setReading] = useState<PriceReading>('exact')

  const read = async (order: Order) => {
    const token = requests.begin()
    if (order.pricetype === 'MARKET' || !hasFineTicks(order.exchange)) {
      setReading('exact')
      return
    }
    setReading('loading')
    try {
      const prices = await getOrderPrices(order.orderid)
      if (!requests.isCurrent(token)) return
      apply(prices)
      setReading('exact')
    } catch {
      if (requests.isCurrent(token)) setReading('failed')
    }
  }

  return { reading, read }
}
