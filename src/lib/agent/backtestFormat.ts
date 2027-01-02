/**
 * How a backtest's figures are written, and the two colours they take, on its card
 * in the chat and on the run's own page (the web keeps these inside
 * `BacktestCard.tsx`, which is its only reader there).
 */

import { CANDLE_PAIRS, isLightTheme } from '@/lib/trading/chartTheme'
import { groupIndian } from '@/lib/trading/format'
import { useThemeStore } from '@/stores/themeStore'

export type Pair = { up: string; down: string }

/** India is this far ahead of UTC. */
const IST_SECONDS = 19_800

export function rupees(value: number | null): string {
  if (value === null) return '-'
  const rounded = Math.round(value)
  return `Rs ${rounded < 0 ? '-' : ''}${groupIndian(Math.abs(rounded).toString())}`
}

export function pct(value: number | null, signed = false): string {
  if (value === null) return '-'
  const sign = signed && value > 0 ? '+' : ''
  return `${sign}${value.toFixed(2)}%`
}

export function ratio(value: number | null): string {
  return value === null ? '-' : value.toFixed(2)
}

export function day(stamp: string): string {
  return stamp.slice(0, 10)
}

/** The day in India. A daily bar begins at midnight there, which is the day before in UTC. */
export function dateOf(seconds: number): string {
  return new Date((seconds + IST_SECONDS) * 1000).toISOString().slice(0, 10)
}

export function toneOf(value: number | null, pair: Pair): string | undefined {
  if (value === null || value === 0) return undefined
  return value > 0 ? pair.up : pair.down
}

/** The chart theme's green and red for the page as drawn. */
export function usePair(): Pair {
  const mode = useThemeStore((state) => state.mode)
  const appMode = useThemeStore((state) => state.appMode)
  return isLightTheme(mode, appMode) ? CANDLE_PAIRS.light : CANDLE_PAIRS.dark
}
