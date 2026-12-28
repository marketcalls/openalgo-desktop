/**
 * Desktop: says on a position's row that its stop does not protect it, or that
 * nobody can say so yet, and what the trader does about it.
 */
import { Badge } from '@/components/ui/badge'
import type { ScalpingPositionRow, StopIssue } from '@/types/scalping'

const TITLE: Record<StopIssue, string> = {
  wrong_side: 'Wrong side',
  on_hold: 'On hold',
  not_watched: 'Not watched',
  not_known: 'Not known',
}

function reasonFor(issue: StopIssue, { side, stopWaitsFor }: ScalpingPositionRow): string {
  if (issue === 'on_hold') {
    return `This stop-loss and target send nothing while ${stopWaitsFor} may still close the position. Check that order, and watch the position yourself until this clears.`
  }
  if (issue === 'not_watched') {
    return 'No prices are reaching OpenAlgo for this contract, so its stop-loss and target cannot act. Watch the position yourself until this clears.'
  }
  if (issue === 'not_known') {
    return 'OpenAlgo has not said yet whether prices reach this stop-loss. Watch the position yourself until this clears.'
  }
  const [held, set] = side === 'BUY' ? ['long', 'short'] : ['short', 'long']
  return `This stop-loss was set for a ${set} position and does not protect this ${held} one. Press Edit and set it again.`
}

export function StopNote({ row }: { row: ScalpingPositionRow }) {
  if (row.stopIssue === null) return null
  return (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs whitespace-normal">
      <Badge variant={row.stopIssue === 'wrong_side' ? 'loss' : 'warning'}>
        {TITLE[row.stopIssue]}
      </Badge>
      <span className="min-w-0 text-foreground">{reasonFor(row.stopIssue, row)}</span>
    </div>
  )
}
