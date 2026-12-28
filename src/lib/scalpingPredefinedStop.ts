/**
 * The scalping terminal's predefined stop-loss and target (desktop, UI-03, to
 * be offered upstream).
 *
 * The web sets them from the page after every accepted order, from whatever
 * price its WebSocket cache holds: a Sell that only takes from a long replaces
 * the long's stop with one for a short. Here the values are checked before the
 * order is sent and go to OpenAlgo with it, as they were entered. OpenAlgo sets
 * the stop once it knows that the order opened a position, also when this page
 * is closed by then, and tells the trader when it cannot.
 */
import type { PredefinedLevel, PredefinedLevels, PredefinedUnit } from '@/types/scalping'

export interface PredefinedConfig {
  slOn: boolean
  slValue: string
  slUnit: PredefinedUnit
  tgtOn: boolean
  tgtValue: string
  tgtUnit: PredefinedUnit
}

function positive(value: string): number | null {
  const n = Number(value)
  return value.trim() !== '' && Number.isFinite(n) && n > 0 ? n : null
}

/**
 * Why the enabled predefined values cannot protect an entry, or null when
 * they can. An entry is not sent while this returns a reason.
 */
export function predefinedConfigProblem(cfg: PredefinedConfig): string | null {
  if (cfg.slOn) {
    const sl = positive(cfg.slValue)
    if (sl === null) return 'Enter a stop-loss above 0, or untick SL.'
    if (cfg.slUnit === 'PCT' && sl >= 100) return 'Enter a stop-loss below 100%, or untick SL.'
  }
  if (cfg.tgtOn && positive(cfg.tgtValue) === null) {
    return 'Enter a target above 0, or untick Target.'
  }
  return null
}

/**
 * What an order carries of `cfg`, or undefined when nothing is enabled. They
 * are measured from `price`, the live price as the order is sent. Without one
 * OpenAlgo asks for it.
 */
export function predefinedLevels(
  cfg: PredefinedConfig,
  price: number | undefined
): PredefinedLevels | undefined {
  const level = (on: boolean, entered: string, unit: PredefinedUnit) => {
    const value = on ? positive(entered) : null
    return value === null ? undefined : ({ value, unit } satisfies PredefinedLevel)
  }
  const sl = level(cfg.slOn, cfg.slValue, cfg.slUnit)
  const target = level(cfg.tgtOn, cfg.tgtValue, cfg.tgtUnit)
  if (!sl && !target) return undefined
  return { sl, target, price }
}
