import type { OptionData } from '@/types/option-chain'

const QUOTE_FIELDS = [
  'ltp',
  'bid',
  'ask',
  'bid_qty',
  'ask_qty',
  'open',
  'high',
  'low',
  'prev_close',
  'volume',
  'oi',
] as const

/**
 * Whether an option chain's answer held no quote for this leg.
 *
 * The answer writes 0 for every figure of a leg the broker did not quote, as
 * the web's does, and says it in no other way. One figure above 0 means a quote
 * came, and then a volume or an open interest of 0 is the broker's own.
 */
export function legHasNoQuote(leg: OptionData): boolean {
  return QUOTE_FIELDS.every((field) => !(leg[field] > 0))
}
