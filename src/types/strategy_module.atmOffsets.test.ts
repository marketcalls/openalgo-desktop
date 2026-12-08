import { describe, expect, it } from 'vitest'
import { ATM_OFFSETS, MAX_ATM_OFFSET } from './strategy_module'

// Desktop addition. Web 3024f59b63 (#2654) widened the wizard's offsets to
// fifty strikes either side of the money, the validator's range, listed in
// chain order so the picker opens on ATM with the near strikes beside it. The
// web carries no test for the list; this one lives apart from the ported
// strategy_module.test.ts so that file keeps the web's shape.
describe('ATM offsets', () => {
  it('run from ITM50 through ATM to OTM50 in chain order', () => {
    expect(MAX_ATM_OFFSET).toBe(50)
    expect(ATM_OFFSETS).toHaveLength(101)
    expect(ATM_OFFSETS.slice(0, 2)).toEqual(['ITM50', 'ITM49'])
    expect(ATM_OFFSETS.slice(48, 53)).toEqual(['ITM2', 'ITM1', 'ATM', 'OTM1', 'OTM2'])
    expect(ATM_OFFSETS.at(-1)).toBe('OTM50')
  })
})
