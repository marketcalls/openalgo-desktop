/**
 * What a backtest's result rests on: whose charges it paid, and what a trader has
 * to know before they trust it (desktop only). On the card in the chat and on the
 * run's own page.
 *
 * The result before charges is the number the chart's own Backtest panel shows
 * for the same strategy, so a trader who compares the two finds the same one.
 */

import { TriangleAlert } from 'lucide-react'
import type { BacktestView } from '@/lib/agent/backtestCard'

export function BacktestBasis({ view }: { view: BacktestView }) {
  const { rateCard, warnings } = view
  if (!rateCard && warnings.length === 0) return null
  return (
    <div className="space-y-2 px-3.5 pb-3 text-[11px] leading-4 text-muted-foreground">
      {rateCard && (
        <p>
          Charges are {rateCard.name}, rates of {rateCard.asOf}
          {rateCard.billedAs.length > 0 && `: ${rateCard.billedAs.join('; ')}`}. Before charges is
          what the chart's Backtest panel shows.
        </p>
      )}
      {warnings.length > 0 && (
        <ul aria-label="What to know about this result" className="space-y-1.5">
          {warnings.map((warning) => (
            <li key={warning} className="flex items-start gap-1.5 text-foreground">
              <TriangleAlert
                className="mt-0.5 h-3 w-3 shrink-0 text-muted-foreground"
                aria-hidden
              />
              <span>{warning}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
