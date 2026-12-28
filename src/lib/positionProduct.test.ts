import { describe, expect, it } from 'vitest'
import { positionProduct } from './positionProduct'

describe('positionProduct', () => {
  it.each(['NFO', 'BFO', 'MCX', 'CDS', 'BCD', 'NCO'])('has one word for a carry on %s', (on) => {
    expect(positionProduct(on, 'CNC')).toBe('NRML')
    expect(positionProduct(on, 'NRML')).toBe('NRML')
    expect(positionProduct(on, 'mis')).toBe('MIS')
  })

  it.each(['NSE', 'BSE', 'CRYPTO'])('leaves what is owned on %s as CNC', (on) => {
    expect(positionProduct(on, 'CNC')).toBe('CNC')
    expect(positionProduct(on, 'NRML')).toBe('NRML')
  })

  it('makes no product of a row without one', () => {
    expect(positionProduct('NFO', undefined)).toBe('')
  })
})
