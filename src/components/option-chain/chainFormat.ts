/**
 * The option chain's number words and column helpers, shared by the page and
 * its rows.
 *
 * Desktop: a figure that did not come reads `--`; the web writes 0.00 or 0,
 * which a trader reads as a price or as no open interest.
 */
import { legHasNoQuote } from '@/lib/chainQuote'
import { MISSING } from '@/lib/classes'
import { cn } from '@/lib/utils'
import type { ColumnKey, OptionData, OptionStrike } from '@/types/option-chain'
import { COLUMN_DEFINITIONS } from '@/types/option-chain'

// Format number in lakhs (divide by 100000)
function formatInLakhs(num: number | undefined | null): string {
  if (num === undefined || num === null || !Number.isFinite(num)) return MISSING
  if (num === 0) return '0'
  const lakhs = num / 100000
  if (lakhs >= 100) {
    return `${lakhs.toFixed(0)}L`
  } else if (lakhs >= 10) {
    return `${lakhs.toFixed(1)}L`
  } else if (lakhs >= 1) {
    return `${lakhs.toFixed(2)}L`
  } else {
    // Less than 1 lakh, show in thousands
    const thousands = num / 1000
    if (thousands >= 1) {
      return `${thousands.toFixed(1)}K`
    }
    return num.toLocaleString()
  }
}

/** A price. Nothing trades or is quoted at 0, so a 0 is a price that did not come. */
export function formatPrice(num: number | undefined | null): string {
  if (!num || !Number.isFinite(num)) return MISSING
  return num.toFixed(2)
}

/** The size of a bid or an ask. Nobody bids for 0, so a 0 is an empty side. */
function formatQuantity(num: number | undefined | null): string {
  return num ? String(num) : MISSING
}

/** A leg's open interest or volume, whose 0 is the broker's own once a quote came. */
function legCount(leg: OptionData | null | undefined, field: 'oi' | 'volume'): number | undefined {
  return !leg || (leg.no_quote ?? legHasNoQuote(leg)) ? undefined : leg[field]
}

/** A side's open interest over the chain, `--` while no leg of it was quoted. */
export function sideOiText(chain: OptionStrike[], side: 'ce' | 'pe', total: number): string {
  const known = chain.some((strike) => legCount(strike[side], 'oi') !== undefined)
  return known ? formatInLakhs(total) : MISSING
}

/**
 * Format a Greek, rendering the missing mark when it is not computable for that leg.
 *
 * A missing Greek is genuinely absent (no quote, an unconvergeable price, an
 * expired chain, or the implied volatility of a chain past its expiry cut-off)
 * and must not be shown as 0.00, which a trader would read as a real value.
 */
function formatGreek(num: number | undefined | null, decimals: number): string {
  if (num === undefined || num === null || !Number.isFinite(num)) return MISSING
  return num.toFixed(decimals)
}

/** Dim the placeholder dash so absent Greeks recede instead of reading as data. */
export function greekMutedClass(num: number | undefined | null): string {
  return num === undefined || num === null || !Number.isFinite(num) ? 'text-text-3' : ''
}

export interface PlaceOrderParams {
  symbol: string
  exchange: string
  action: 'BUY' | 'SELL'
  lotSize: number
  tickSize: number
}

/** A column's alignment, read from its definition. */
export function columnAlignClass(key: ColumnKey): string {
  const colDef = COLUMN_DEFINITIONS.find((c) => c.key === key)
  return cn(
    colDef?.align === 'right' && 'text-right',
    colDef?.align === 'center' && 'text-center',
    colDef?.align === 'left' && 'text-left'
  )
}

/** The column's word without its side, so a call and a put column share one key. */
export function columnField(key: ColumnKey): string {
  return key.slice(3)
}

/** A side's bid-ask spread, or null until both sides of the book are quoted. */
export function legSpread(leg: OptionData | null | undefined): number | null {
  return leg && leg.bid > 0 && leg.ask > 0 ? leg.ask - leg.bid : null
}

/**
 * What a chain cell shows for one side's field. The row draws it and the page
 * sizes the columns by it, so the two cannot disagree on a value's length.
 */
export function chainValueText(leg: OptionData | null | undefined, field: string): string {
  switch (field) {
    case 'oi':
      return formatInLakhs(legCount(leg, 'oi'))
    case 'volume':
      return formatInLakhs(legCount(leg, 'volume'))
    case 'bid_qty':
      return formatQuantity(leg?.bid_qty)
    case 'ask_qty':
      return formatQuantity(leg?.ask_qty)
    case 'bid':
      return formatPrice(leg?.bid)
    case 'ltp':
      return formatPrice(leg?.ltp)
    case 'ask':
      return formatPrice(leg?.ask)
    case 'spread':
      return legSpread(leg)?.toFixed(2) ?? MISSING
    case 'iv':
      return formatGreek(leg?.implied_volatility, 2)
    case 'delta':
      return formatGreek(leg?.delta, 4)
    case 'gamma':
      return formatGreek(leg?.gamma, 4)
    case 'theta':
      return formatGreek(leg?.theta, 2)
    case 'vega':
      return formatGreek(leg?.vega, 2)
    default:
      return ''
  }
}

/** The most characters any visible value in the chain takes. */
export function widestChainValue(
  chain: OptionStrike[] | undefined,
  ceColumns: ColumnKey[],
  peColumns: ColumnKey[]
): number {
  let widest = 0
  for (const strike of chain ?? []) {
    for (const key of ceColumns) {
      widest = Math.max(widest, chainValueText(strike.ce, columnField(key)).length)
    }
    for (const key of peColumns) {
      widest = Math.max(widest, chainValueText(strike.pe, columnField(key)).length)
    }
  }
  return widest
}

/**
 * On a phone the chain shows two columns a side: OI and LTP, or Delta and LTP
 * with the Greeks on. Every other visible column is listed in the strike's
 * detail row, opened by tapping the strike.
 */
export function phoneColumns(columns: ColumnKey[], greeks: boolean): ColumnKey[] {
  const wanted = greeks ? ['delta', 'ltp'] : ['oi', 'ltp']
  const kept = columns.filter((key) => wanted.includes(columnField(key)))
  return kept.length > 0 ? kept : columns.slice(0, 2)
}

/** A row in the phone's chain settings sheet: 44 high, the word at the left. */
export const SHEET_ROW =
  'text-foreground h-11 w-full justify-start gap-3 rounded-none px-4 text-sm font-normal'
