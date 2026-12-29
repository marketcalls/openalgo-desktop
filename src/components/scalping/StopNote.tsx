/**
 * Desktop: says on a position's row that its stop does not protect it, that
 * nobody can say so yet, or that its exit has not got through (the web's
 * `StopExitNote`), and what the trader does about it.
 */
import { Badge } from '@/components/ui/badge'
import type { ScalpingPositionRow, StopIssue } from '@/types/scalping'

const TITLE: Record<StopIssue, string> = {
  nothing_set: 'Nothing set',
  wrong_side: 'Wrong side',
  on_hold: 'On hold',
  not_watched: 'Not watched',
  not_known: 'Not known',
  retrying: 'Trying again',
  needs_you: 'Needs you',
  needs_you_retrying: 'Needs you, trying again',
}

/** What is set on the row, as a sentence names it, and whether it is one thing. */
function levelsOf({ sl, target }: ScalpingPositionRow): { set: string; isOne: boolean } {
  if (target === null) return { set: 'stop-loss', isOne: true }
  if (sl === null) return { set: 'target', isOne: true }
  return { set: 'stop-loss and target', isOne: false }
}

const URGENT = new Set<StopIssue>(['wrong_side', 'needs_you', 'needs_you_retrying'])

function reasonFor(issue: StopIssue, row: ScalpingPositionRow): string {
  const { side, stopWaitsFor, stopExitMessage } = row
  if (issue === 'nothing_set') {
    return 'No stop-loss and no target is set here, so OpenAlgo does not close this position by its price. Press Set to set one.'
  }
  const { set, isOne } = levelsOf(row)
  if (issue === 'on_hold') {
    return `This ${set} ${isOne ? 'sends' : 'send'} nothing while ${stopWaitsFor} may still close the position. Check that order, and watch the position yourself until this clears.`
  }
  if (issue === 'not_watched') {
    return `No prices are reaching OpenAlgo for this contract, so its ${set} cannot act. Watch the position yourself until this clears.`
  }
  if (issue === 'not_known') {
    return `OpenAlgo has not said yet whether prices reach this ${set}. Watch the position yourself until this clears.`
  }
  if (issue !== 'wrong_side') {
    return stopExitMessage || 'Its exit has not got through. Check the order book and the position.'
  }
  const [held, other] = side === 'BUY' ? ['long', 'short'] : ['short', 'long']
  const was = isOne ? 'was' : 'were'
  const does = isOne ? 'does' : 'do'
  // A target closes a position; it does not protect one.
  const guards = row.sl === null ? 'close' : 'protect'
  return `This ${set} ${was} set for a ${other} position and ${does} not ${guards} this ${held} one. Press Edit and set it again.`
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
