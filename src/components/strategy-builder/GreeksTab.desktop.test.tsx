import { render, screen, within } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import type { StrategyLeg } from '@/lib/strategyMath'
import { makeFormatCurrency } from '@/lib/utils'
import { GreeksTab, type LegGreeks } from './GreeksTab'

/**
 * The Greeks tab's decimal figures are grouped the Indian way (web
 * openalgo#2666). The web's own GreeksTab.test.tsx, carried over unchanged,
 * checks only figures under 1,000 in decimal mode, so these cases live here
 * and the web's file still carries over by diff.
 */

// 4,000 lots of 75: a position of 3,00,000 units, so every Greek but gamma
// reaches lakhs, where Indian grouping (1,50,000) and Western (150,000) differ.
const LARGE_LEG: StrategyLeg = {
  id: 'call',
  segment: 'OPTION',
  side: 'BUY',
  lots: 4000,
  lotSize: 75,
  expiry: '13AUG26',
  strike: 24_600,
  optionType: 'CE',
  price: 100,
  iv: 20,
  active: true,
  symbol: 'NIFTY13AUG2624600CE',
}

const LARGE_GREEKS: Record<string, LegGreeks> = {
  call: { legId: 'call', iv: 20, delta: 0.5, gamma: 0.02, theta: -12, vega: 8 },
}

describe('GreeksTab decimal values', () => {
  it('groups the leg and positional Greeks the Indian way', () => {
    render(
      <GreeksTab
        legs={[LARGE_LEG]}
        greeksByLeg={LARGE_GREEKS}
        formatCurrency={makeFormatCurrency(null)}
      />
    )

    // Hand-derived at +1 * 4,000 * 75 = 3,00,000 units: delta 0.5, theta -12,
    // gamma 0.02 and vega 8 per unit.
    const legRow = screen.getByText(/13AUG26 24600CE/).closest('tr')
    expect(legRow).not.toBeNull()
    const cells = within(legRow as HTMLElement)
      .getAllByRole('cell')
      .map((cell) => cell.textContent)
    expect(cells.slice(1)).toEqual([
      '20.00',
      '1,50,000.00',
      '-36,00,000.00',
      '6,000.000000',
      '24,00,000.00',
    ])

    expect(screen.getByTestId('net-delta').textContent).toBe('1,50,000.00')
    expect(screen.getByTestId('net-theta').textContent).toBe('-36,00,000.00')
    expect(screen.getByTestId('net-gamma').textContent).toBe('6,000.000000')
    expect(screen.getByTestId('net-vega').textContent).toBe('24,00,000.00')
  })
})
