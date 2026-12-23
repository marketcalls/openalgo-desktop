import { INSET, RULE_LINE } from '@/lib/classes'
import { cn } from '@/lib/utils'
import type { ForwardSource } from '@/types/option-chain'

/**
 * How a chain tool's numbers are computed, in one line under its charts:
 * the model, the price it is computed against and the part of the chain it
 * covers, so numbers that differ between tools (or from a whole-chain
 * figure elsewhere) are not read as errors.
 *
 * Desktop: the web pages do not say (TOOLS-15).
 */
export type ToolModel = 'gex' | 'ivsmile' | 'oi' | 'maxpain'

function scope(strikes: number): string {
  return `the ${strikes} strikes around the ATM strike shown here, not the whole option chain`
}

// Web openalgo#2768 and #2769: GEX and IV Smile price off the expiry's
// checked forward, as the Option Chain's Greeks do.
const ON_THE_FORWARD =
  "the Black-76 model on the expiry's forward, the one its ATM call and put imply, as the " +
  "Option Chain's Greeks do"

function forwardFallback(source: ForwardSource | null | undefined): string {
  return source === 'underlying'
    ? ' The chain gave no forward the underlying price supports, so the underlying price stands in.'
    : ''
}

export function toolModelText(
  model: ToolModel,
  strikes: number,
  forwardSource?: ForwardSource | null
): string {
  switch (model) {
    case 'gex':
      return (
        'GEX per strike is gamma × open interest in the units the price is quoted in, calls ' +
        'minus puts: NFO and BFO open interest as your broker reports it, each MCX lot ' +
        `counted at its contract's units. Gamma uses ${ON_THE_FORWARD} (the underlying ` +
        `price when the chain gives none). Totals cover ${scope(strikes)}.`
      )
    case 'ivsmile':
      return (
        `Implied volatility uses ${ON_THE_FORWARD}.${forwardFallback(forwardSource)} ` +
        `ATM IV and skew come from ${scope(strikes)}.`
      )
    case 'oi':
      return `Totals and PCR cover ${scope(strikes)}. Open interest is as your broker reports it.`
    case 'maxpain':
      return (
        `Max pain is worked out over ${scope(strikes)}, with open interest in the units the ` +
        "price is quoted in: each MCX lot counted at its contract's units."
      )
  }
}

export function ToolModelNote({
  model,
  strikes,
  forwardSource,
}: {
  model: ToolModel
  strikes: number
  /** Where the tool's forward came from, when its answer says. */
  forwardSource?: ForwardSource | null
}) {
  if (!(strikes > 0)) return null
  return (
    <p
      className={cn('border-t py-2 text-xs leading-4 text-text-3', RULE_LINE, INSET)}
      data-testid="tool-model-note"
    >
      {toolModelText(model, strikes, forwardSource)}
    </p>
  )
}
