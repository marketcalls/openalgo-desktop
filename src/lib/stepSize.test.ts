import { describe, expect, it } from 'vitest'
import { roundToStep, stepDecimals } from './stepSize'

describe('stepDecimals', () => {
  it.each([
    [1, 0],
    [0.05, 2],
    [0.0025, 4],
    [0.00001, 5],
    [1e-9, 9],
    [2.5e-7, 8],
  ])('%s needs %s decimals', (step, decimals) => {
    expect(stepDecimals(step)).toBe(decimals)
  })
})

describe('roundToStep', () => {
  it('keeps a price on a fine tick', () => {
    expect(roundToStep(0.08123, 0.00001)).toBe(0.08123)
    expect(roundToStep(84.3533, 0.0025)).toBe(84.3525)
    expect(roundToStep(0.000000123, 1e-9)).toBe(0.000000123)
  })

  it('rounds as before on a tick of 0.05', () => {
    expect(roundToStep(140.93, 0.05)).toBe(140.95)
    expect(roundToStep(2819 * 0.05, 0.05)).toBe(140.95)
  })

  it('leaves a value alone when the step is not known', () => {
    expect(roundToStep(0.08123, 0)).toBe(0.08123)
    expect(roundToStep(0.08123, Number.NaN)).toBe(0.08123)
  })

  it('counts lots below one without a floating-point tail', () => {
    expect(9 * 0.001).not.toBe(0.009)
    expect(roundToStep(9 * 0.001, 0.001)).toBe(0.009)
  })
})
