/**
 * UI-02: the stop-loss dialog closes only once the save or the removal is
 * acknowledged. The web closed it as soon as Save was pressed, so a failed
 * save left the trader believing the position was protected.
 */
import { describe, expect, it, vi } from 'vitest'
import type { SLState, StopToSave } from '@/hooks/useTrailingSL'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import type { SelectedLeg } from '@/types/scalping'
import { SetSLDialog } from './SetSLDialog'

const leg: SelectedLeg = {
  symbol: 'NIFTY28OCT2625000CE',
  exchange: 'NFO',
  optionType: 'CE',
  strike: 25000,
  lotsize: 75,
  tickSize: 0.05,
}

const existing: SLState = {
  symbol: leg.symbol,
  exchange: 'NFO',
  product: 'NRML',
  side: 'BUY',
  entry: 100,
  quantity: 75,
  initialSl: 90,
  trailingEnabled: false,
  trailingStep: 0,
  highestPrice: 100,
  lowestPrice: 100,
  currentSl: 90,
  target: 0,
  active: true,
}

function dialog(props: {
  onSave: (sl: StopToSave) => Promise<boolean>
  onClear?: () => Promise<boolean>
  existing?: SLState
  side?: 'BUY' | 'SELL'
  entryPrice?: number
  ltp?: number
}) {
  const onOpenChange = vi.fn()
  render(
    <SetSLDialog
      open
      onOpenChange={onOpenChange}
      leg={leg}
      product="NRML"
      side="BUY"
      entryPrice={100}
      quantity={75}
      ltp={100}
      {...props}
    />
  )
  return onOpenChange
}

describe('SetSLDialog waits for the server', () => {
  it('stays open when the save failed', async () => {
    const onSave = vi.fn().mockResolvedValue(false)
    const onOpenChange = dialog({ onSave })
    await userEvent.type(screen.getByLabelText('Stop-loss price'), '90')
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled())
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
  })

  it('closes once the save is acknowledged', async () => {
    const onSave = vi.fn().mockResolvedValue(true)
    const onOpenChange = dialog({ onSave })
    await userEvent.type(screen.getByLabelText('Stop-loss price'), '90')
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false))
  })

  it('stays open when removing the stop failed', async () => {
    const onClear = vi.fn().mockResolvedValue(false)
    const onOpenChange = dialog({ onSave: vi.fn(), onClear, existing })
    await userEvent.click(screen.getByRole('button', { name: 'Clear SL' }))
    await waitFor(() => expect(onClear).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Clear SL' })).toBeEnabled())
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
  })
})

describe('SetSLDialog and a stop that has trailed', () => {
  // Bought at 100 with the stop at 95 and a step of 5; the price reached 125.
  const trailed: SLState = {
    ...existing,
    initialSl: 95,
    currentSl: 120,
    highestPrice: 125,
    trailingEnabled: true,
    trailingStep: 5,
  }
  const open = (over: Partial<Parameters<typeof SetSLDialog>[0]> = {}) => (
    <SetSLDialog
      open
      onOpenChange={() => {}}
      leg={leg}
      product="NRML"
      side="BUY"
      entryPrice={100}
      quantity={75}
      ltp={121}
      existing={trailed}
      onSave={async () => true}
      {...over}
    />
  )
  const field = () => screen.getByLabelText('Stop-loss price')
  const retype = async (value: string, input = field()) => {
    await userEvent.clear(input)
    await userEvent.type(input, value)
  }
  const trailing = () => screen.getByRole('checkbox', { name: 'Enable trailing stop-loss' })

  it('leaves the level it has trailed to alone when only the target changes', async () => {
    const onSave = vi.fn().mockResolvedValue(true)
    render(open({ onSave }))
    expect(screen.getByText(/It has trailed to 120\.00/)).toBeInTheDocument()
    await retype('130', screen.getByLabelText('Target price (optional)'))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    const sent = onSave.mock.calls[0][0]
    expect(sent).toMatchObject({ initialSl: 95, trailingStep: 5, target: 130 })
    for (const level of ['currentSl', 'highestPrice', 'lowestPrice']) {
      expect(sent).not.toHaveProperty(level)
    }
  })

  it('says before Save that the stop goes back, with both prices', async () => {
    const onSave = vi.fn().mockResolvedValue(true)
    render(open({ onSave }))
    await retype('3', screen.getByLabelText('Trailing step'))
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Saving puts the stop-loss back from 120.00 to 95.00, the price it was first set at, and it trails again from the next price. To keep it at 120.00, enter 120.00 as the stop-loss price.'
    )
    await userEvent.click(trailing())
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Saving puts the stop-loss back from 120.00 to 95.00, the price it was first set at. To keep it at 120.00, enter 120.00 as the stop-loss price.'
    )
    // As it says: 95 now, or 120 once that is entered.
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0]).toMatchObject({ trailingEnabled: false, currentSl: 95 })
    await retype('120')
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(2))
    expect(onSave.mock.calls[1][0]).toMatchObject({ trailingEnabled: false, currentSl: 120 })
  })

  it.each([
    ['has not trailed yet', { existing: { ...trailed, currentSl: 95 } }],
    ['was set for the other side', { side: 'SELL' as const }],
  ])('says nothing of going back when the stop %s', async (_name, over) => {
    render(open(over))
    await userEvent.click(trailing())
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('keeps what the trader is changing while the stop trails on', async () => {
    const { rerender } = render(open())
    await retype('119')
    await userEvent.click(trailing())
    rerender(open({ existing: { ...trailed, currentSl: 121, highestPrice: 126 } }))
    expect(field()).toHaveValue(119)
    expect(trailing()).not.toBeChecked()
    // The stop itself was changed elsewhere: the fields follow it.
    rerender(open({ existing: { ...trailed, initialSl: 110 } }))
    expect(field()).toHaveValue(110)
    expect(trailing()).toBeChecked()
  })
})

describe('SetSLDialog on a position with a target alone', () => {
  // OpenAlgo keeps it with a stop that no price reaches.
  const targetAlone = (side: 'BUY' | 'SELL', none: number, target: number) => {
    const onSave = vi.fn().mockResolvedValue(true)
    const alone = { ...existing, side, initialSl: none, currentSl: none, target }
    render(
      <SetSLDialog
        open
        onOpenChange={() => {}}
        leg={leg}
        product="NRML"
        side={side}
        entryPrice={100}
        quantity={75}
        ltp={100}
        existing={alone}
        onSave={onSave}
      />
    )
    return onSave
  }
  const stopLoss = () => screen.getByLabelText('Stop-loss price')
  const save = () => screen.getByRole('button', { name: 'Save' })

  it.each([
    ['a long', 'BUY' as const, 0, 110, '120'],
    ['a short', 'SELL' as const, Number.MAX_SAFE_INTEGER, 90, '80'],
  ])('shows no stop-loss on %s, and saves another target', async (_name, side, none, was, to) => {
    const onSave = targetAlone(side, none, was)
    expect(stopLoss()).toHaveValue(null)
    expect(screen.getByText('Only a target is set, no stop-loss.')).toBeInTheDocument()
    const target = screen.getByLabelText('Target price (optional)')
    await userEvent.clear(target)
    expect(save()).toBeDisabled()
    await userEvent.type(target, to)
    await userEvent.click(save())
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    const sent = onSave.mock.calls[0][0]
    expect(sent).toMatchObject({ side, initialSl: none, target: Number(to) })
    expect(sent).not.toHaveProperty('currentSl')
  })

  it.each([
    ['a long', 'BUY' as const, 0, '120'],
    ['a short', 'SELL' as const, Number.MAX_SAFE_INTEGER, '80'],
  ])('does not say that a target is set when none is, on %s', async (_name, side, none, to) => {
    const onSave = targetAlone(side, none, 0)
    const target = screen.getByLabelText('Target price (optional)')
    expect([stopLoss(), target].map((field) => (field as HTMLInputElement).value)).toEqual(['', ''])
    expect(screen.queryByText(/Only a target is set/)).not.toBeInTheDocument()
    expect(save()).toBeDisabled()
    await userEvent.type(target, to)
    await userEvent.click(save())
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0]).toMatchObject({ initialSl: none, target: Number(to) })
  })

  it('saves a stop-loss that is entered, and trails only from one', async () => {
    const onSave = targetAlone('BUY', 0, 110)
    await userEvent.click(screen.getByRole('checkbox', { name: 'Enable trailing stop-loss' }))
    await userEvent.type(screen.getByLabelText('Trailing step'), '5')
    expect(save()).toBeDisabled()
    await userEvent.type(stopLoss(), '90')
    expect(screen.queryByText('Only a target is set, no stop-loss.')).not.toBeInTheDocument()
    await userEvent.click(save())
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0]).toMatchObject({ initialSl: 90, currentSl: 90, target: 110 })
  })
})

describe('SetSLDialog and a target without a stop-loss', () => {
  const NONE = { BUY: 0, SELL: Number.MAX_SAFE_INTEGER }
  const ONLY = 'Only a target is set, no stop-loss.'
  const REMOVES = 'Saving removes the stop-loss. A target alone does not protect the position.'
  const stopLoss = () => screen.getByLabelText('Stop-loss price')
  const target = () => screen.getByLabelText('Target price (optional)')
  const save = () => screen.getByRole('button', { name: 'Save' })
  const open = (side: 'BUY' | 'SELL', row?: Partial<SLState>) => {
    const onSave = vi.fn().mockResolvedValue(true)
    dialog({ onSave, side, existing: row && { ...existing, ...row } })
    return onSave
  }
  // The other side's row: with a stop-loss that trails, and with a target alone.
  const trailing = { trailingEnabled: true, trailingStep: 5, highestPrice: 120, lowestPrice: 80 }
  const ofA = {
    long: { side: 'BUY' as const, initialSl: 88, currentSl: 115, target: 114, ...trailing },
    short: { side: 'SELL' as const, initialSl: 112, currentSl: 85, target: 86, ...trailing },
    longTarget: { side: 'BUY' as const, initialSl: NONE.BUY, currentSl: NONE.BUY, target: 114 },
    shortTarget: { side: 'SELL' as const, initialSl: NONE.SELL, currentSl: NONE.SELL, target: 86 },
  }

  it.each([
    ['a long with nothing set', 'BUY' as const, undefined, '120'],
    ['a short with nothing set', 'SELL' as const, undefined, '80'],
    ['a long whose row is a short with a stop-loss', 'BUY' as const, ofA.short, '120'],
    ['a short whose row is a long with a stop-loss', 'SELL' as const, ofA.long, '80'],
    ['a long whose row is a short with a target', 'BUY' as const, ofA.shortTarget, '120'],
    ['a short whose row is a long with a target', 'SELL' as const, ofA.longTarget, '80'],
  ])('is saved for the side that is held: %s', async (_name, side, row, to) => {
    const onSave = open(side, row)
    expect(screen.queryByText(ONLY)).not.toBeInTheDocument()
    const trails = screen.getByRole('checkbox', { name: 'Enable trailing stop-loss' })
    if (row && 'trailingEnabled' in row) await userEvent.click(trails)
    await userEvent.clear(stopLoss())
    await userEvent.clear(target())
    expect(save()).toBeDisabled()
    await userEvent.type(target(), to)
    expect(screen.queryByText(REMOVES)).not.toBeInTheDocument()
    await userEvent.click(save())
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    // Every level is sent: one left out would stay as it was for the other side.
    expect(onSave.mock.calls[0][0]).toMatchObject({
      side,
      initialSl: NONE[side],
      currentSl: NONE[side],
      trailingEnabled: false,
      highestPrice: 100,
      lowestPrice: 100,
      target: Number(to),
    })
  })

  it.each([
    ['a long', 'BUY' as const, '99', 'Long (BUY): target must be above 100.00'],
    ['a short', 'SELL' as const, '101', 'Short (SELL): target must be below 100.00'],
  ])('is refused once the price has passed it, on %s', async (_name, side, to, says) => {
    open(side)
    await userEvent.type(target(), to)
    expect(screen.getByText(says)).toBeInTheDocument()
    expect(save()).toBeDisabled()
  })

  it('says before Save that it takes the stop-loss away', async () => {
    const onSave = open('BUY', { target: 110 })
    await userEvent.clear(stopLoss())
    expect(screen.getByRole('alert')).toHaveTextContent(REMOVES)
    await userEvent.click(save())
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0]).toMatchObject({ initialSl: 0, currentSl: 0, target: 110 })
  })

  it('is not saved while the stop-loss field holds what is no number', async () => {
    const onSave = open('BUY')
    await userEvent.type(target(), '120')
    // "90,5" in a browser that lets it be typed: the field is read as empty.
    Object.defineProperty(stopLoss(), 'validity', { value: { badInput: true } })
    await userEvent.click(save())
    expect(screen.getByText('Enter the stop-loss as a number, or empty the field.')).toBeVisible()
    expect(onSave).not.toHaveBeenCalled()
  })
})

describe('SetSLDialog without an average price', () => {
  it('measures the stop from the last price, as the average is not known', async () => {
    const onSave = vi.fn().mockResolvedValue(true)
    dialog({ onSave, entryPrice: undefined })
    // The last price moves, so it is never shown as the entry.
    expect(screen.getByText('Entry').parentElement).toHaveTextContent('Entry--')
    await userEvent.type(screen.getByLabelText('Stop-loss price'), '90')
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0]).toMatchObject({ entry: 100 })
  })

  it('waits for a price when there is none at all, and says so', async () => {
    dialog({ onSave: vi.fn(), entryPrice: undefined, ltp: undefined })
    await userEvent.type(screen.getByLabelText('Stop-loss price'), '90')
    expect(screen.getByText(/No price is known for this leg yet/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
  })
})
