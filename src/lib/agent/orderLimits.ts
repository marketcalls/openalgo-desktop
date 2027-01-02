// The trader's order limits for bots, in words.

import type { AgentSettings } from '@/api/agent'

/** An amount kept as a decimal string, in rupees: `₹5,00,000`, with paise only where there are any. */
export function rupees(amount: string): string {
  const value = Number(amount)
  return value.toLocaleString('en-IN', {
    style: 'currency',
    currency: 'INR',
    minimumFractionDigits: Number.isInteger(value) ? 0 : 2,
    maximumFractionDigits: 2,
  })
}

const ALL_OF_IT = 100

function symbolsLine({ symbol_allowlist: only, symbol_blocklist: never }: AgentSettings): string {
  const but = never.length > 0 ? ` but ${never.join(', ')}` : ''
  if (only.length > 0) return `It may trade only these symbols: ${only.join(', ')}${but}.`
  return `No list of allowed symbols is set, so it may trade every symbol${but}.`
}

/** What each of the limits holds an order to, and which of them hold it to nothing. */
export function orderLimitLines(settings: AgentSettings): string[] {
  const funds = Number(settings.max_funds_utilization_pct)
  const price = Number(settings.max_price_deviation_pct)
  const quantity = settings.max_order_quantity.toLocaleString('en-IN')
  return [
    `One order is worth at most ${rupees(settings.max_order_value)}, with a quantity of at most ${quantity}.`,
    funds < ALL_OF_IT
      ? `One buy uses at most ${funds}% of your available funds.`
      : 'No limit on your funds is set, so one buy may use all that is available.',
    price < ALL_OF_IT
      ? `A limit or trigger price is at most ${price}% from the last price.`
      : 'No limit on how far a price may be from the last price is set.',
    symbolsLine(settings),
  ]
}
