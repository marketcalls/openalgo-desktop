/**
 * Rounding to an instrument's step: its tick for a price, its lot for a size.
 *
 * The web rounds every price in the order ticket to two decimals. A currency
 * contract ticks at 0.0025 and most crypto markets finer still, so 0.08123
 * became 0.08; and nine lots of 0.001 came out as 0.009000000000000001.
 */

/** Decimal places a step needs: 0.05 is 2, 0.0025 is 4, 1e-9 is 9. */
export function stepDecimals(step: number): number {
  const [digits, exponent = '0'] = String(step).split('e')
  const fraction = digits.split('.')[1]?.length ?? 0
  return Math.min(20, Math.max(0, fraction - Number(exponent)))
}

/** The nearest multiple of `step`; the value itself when there is no step. */
export function roundToStep(value: number, step: number): number {
  if (!(step > 0)) return value
  return Number((Math.round(value / step) * step).toFixed(stepDecimals(step)))
}
