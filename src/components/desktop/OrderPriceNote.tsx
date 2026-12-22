import type { PriceReading } from '@/hooks/useExactOrderPrices'

/** Says when the prices in the Modify form may not be the order's own. */
export function OrderPriceNote({ reading }: { reading: PriceReading }) {
  if (reading === 'exact') return null
  return (
    <p role="status" className="text-sm text-muted-foreground">
      {reading === 'loading'
        ? "Reading the order's exact price..."
        : "OpenAlgo could not read this order's exact price, so the price shown is rounded to 2 decimals. Check it before you modify the order."}
    </p>
  )
}
