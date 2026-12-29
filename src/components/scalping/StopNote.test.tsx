/**
 * A row's note speaks of what is set on it: a stop-loss, a target, or both. A
 * position with a target alone has no stop-loss that could act or protect it.
 */
import { describe, expect, it } from 'vitest'
import { render, screen } from '@/test/test-utils'
import type { ScalpingPositionRow, StopIssue } from '@/types/scalping'
import { StopNote } from './StopNote'

/** A long with these levels, whose stop has `stopIssue`. */
const row = (stopIssue: StopIssue, sl: number | null, target: number | null) =>
  ({
    side: 'BUY',
    netQty: 65,
    sl,
    target,
    stopIssue,
    stopAlso: null,
    stopWaitsFor: 'order 7',
  }) as ScalpingPositionRow

describe('StopNote names what is set on the row', () => {
  it.each<[StopIssue, number | null, number | null, string]>([
    ['on_hold', 95, null, 'This stop-loss sends nothing while order 7 may still close'],
    ['on_hold', null, 110, 'This target sends nothing while order 7 may still close'],
    ['on_hold', 95, 110, 'This stop-loss and target send nothing while order 7 may still close'],
    ['not_watched', 95, null, 'so its stop-loss cannot act.'],
    ['not_watched', null, 110, 'so its target cannot act.'],
    ['not_watched', 95, 110, 'so its stop-loss and target cannot act.'],
    ['not_known', 95, null, 'whether prices reach this stop-loss.'],
    ['not_known', null, 110, 'whether prices reach this target.'],
    ['wrong_side', 95, null, 'This stop-loss was set for a short position and does not protect'],
    ['wrong_side', null, 110, 'This target was set for a short position and does not close'],
    ['wrong_side', 95, 110, 'This stop-loss and target were set for a short position'],
  ])('%s, stop-loss %s, target %s', (issue, sl, target, says) => {
    const { container } = render(<StopNote row={row(issue, sl, target)} />)
    expect(container).toHaveTextContent(says)
    if (sl === null) expect(screen.queryByText(/stop/)).not.toBeInTheDocument()
  })

  it('that nothing is set, and what follows from it', () => {
    const { container } = render(<StopNote row={row('nothing_set', null, null)} />)
    expect(screen.getByText('Nothing set')).toBeInTheDocument()
    expect(container).toHaveTextContent(
      'No stop-loss and no target is set here, so OpenAlgo does not close this position by its price. Press Set to set one.'
    )
  })
})
