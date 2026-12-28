/**
 * Desktop: says on a position's row that its stop does not protect it, that
 * nobody can say so yet, or that its exit has not got through (the web's
 * `StopExitNote`), and what the trader does about it.
 */
import { Badge } from '@/components/ui/badge'
import type { ScalpingPositionRow, StopIssue } from '@/types/scalping'

const TITLE: Record<StopIssue, string> = {
  wrong_side: 'Wrong side',
  on_hold: 'On hold',
  not_watched: 'Not watched',
  not_known: 'Not known',
  retrying: 'Trying again',
  needs_you: 'Needs you',
  needs_you_retrying: 'Needs you, trying again',
}

const URGENT = new Set<StopIssue>(['wrong_side', 'needs_you', 'needs_you_retrying'])

function reasonFor(issue: StopIssue, row: ScalpingPositionRow): string {
  const { side, stopWaitsFor, stopExitMessage } = row
  if (issue === 'on_hold') {
    return `This stop-loss and target send nothing while ${stopWaitsFor} may still close the position. Check that order, and watch the position yourself until this clears.`
  }
  if (issue === 'not_watched') {
    return 'No prices are reaching OpenAlgo for this contract, so its stop-loss and target cannot act. Watch the position yourself until this clears.'
  }
  if (issue === 'not_known') {
    return 'OpenAlgo has not said yet whether prices reach this stop-loss. Watch the position yourself until this clears.'
  }
  if (issue !== 'wrong_side') {
    return stopExitMessage || 'Its exit has not got through. Check the order book and the position.'
  }
  const [held, set] = side === 'BUY' ? ['long', 'short'] : ['short', 'long']
  return `This stop-loss was set for a ${set} position and does not protect this ${held} one. Press Edit and set it again.`
}

export function StopNote({ row }: { row: ScalpingPositionRow }) {
  const issues = [row.stopIssue, row.stopAlso].filter((issue) => issue !== null)
  return issues.map((issue) => (
    <div
      key={issue}
      className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs whitespace-normal"
    >
      <Badge variant={URGENT.has(issue) ? 'loss' : 'warning'}>{TITLE[issue]}</Badge>
      <span className="min-w-0 text-foreground">{reasonFor(issue, row)}</span>
    </div>
  ))
}
