import { describe, expect, it, vi } from 'vitest'
import { expectControlsNamed } from '@/test/a11y-utils'
import { render, screen } from '@/test/test-utils'
import type { Leg } from '@/types/strategy_module'
import { LegCard, SignalLegCard } from './LegCards'

/**
 * Every field of a leg says what it is to a screen reader, with two legs on
 * the page: the labels stood beside the fields without naming them, on
 * OpenAlgo web as well (docs/web-sync).
 */

vi.mock('@/api/strategy_module', () => ({
  useExpiryResolution: () => ({ resolve: () => '27-OCT-26', isLoading: false, error: null }),
  useLotSize: () => ({ lotSize: 65, isLoading: false }),
  useUnderlyingSearch: () => ({ results: [], isLoading: false, error: null }),
}))

const batch = (id: number): Leg => ({
  id,
  segment: 'options',
  position: 'S',
  lots: 1,
  option_type: 'CE',
  strike_mode: 'atm',
  atm_offset: 'ATM',
  expiry: 'monthly',
})

const signal = (id: number): Leg => ({
  id,
  segment: 'futures',
  symbol: 'NIFTY',
  exchange: 'NFO',
  side: 'both',
  qty: 1,
  qty_mode: 'lots',
  expiry: 'monthly',
})

const RISK = ['Stop Loss (pts)', 'Target (pts)', 'Trail SL: X (pts)', 'Trail SL: Y (step)']

const noop = () => {}

describe('a leg of a strategy', () => {
  it('names its fields when the legs are entered together', async () => {
    const { container } = render(
      <>
        {[1, 2].map((id, index) => (
          <LegCard
            key={id}
            leg={id === 1 ? batch(id) : { ...batch(id), strike_mode: 'strike', strike: 25000 }}
            tab="weekly_monthly"
            index={index}
            expiry={{ date: '27-OCT-26', isLoading: false, error: null }}
            onChange={noop}
            onRemove={noop}
            onOpenStrikePicker={noop}
            removable
          />
        ))}
      </>
    )
    expect(screen.getAllByRole('combobox', { name: 'Segment' })).toHaveLength(2)
    expect(screen.getAllByRole('combobox', { name: 'Expiry' })).toHaveLength(2)
    expect(screen.getAllByRole('spinbutton', { name: 'Lots' })).toHaveLength(2)
    expect(screen.getByRole('combobox', { name: 'Strike offset' })).toHaveValue('ATM')
    expect(screen.getByRole('spinbutton', { name: 'Strike value' })).toHaveValue(25000)
    for (const name of RISK) expect(screen.getAllByRole('spinbutton', { name })).toHaveLength(2)
    await expectControlsNamed(container)
  })

  it('names its fields when each leg waits for its own signal', async () => {
    const { container } = render(
      <>
        {[1, 2].map((id, index) => (
          <SignalLegCard
            key={id}
            leg={signal(id)}
            tab="weekly_monthly"
            index={index}
            onChange={noop}
            onRemove={noop}
            removable
          />
        ))}
      </>
    )
    expect(screen.getAllByRole('textbox', { name: 'Symbol' })).toHaveLength(2)
    for (const name of ['Exchange', 'Segment', 'Expiry', 'Side']) {
      expect(screen.getAllByRole('combobox', { name })).toHaveLength(2)
    }
    expect(screen.getAllByRole('spinbutton', { name: 'Lots' })).toHaveLength(2)
    for (const name of RISK) expect(screen.getAllByRole('spinbutton', { name })).toHaveLength(2)
    await expectControlsNamed(container)
  })
})
