// Desktop-only: one change to what a bot keeps, waiting for the trader.

import { keepChange } from '@/lib/agent/keeps'
import { WholeText } from './SaveRequest'

interface KeepRequestProps {
  tool: string
  args: Record<string, unknown>
  /** Why the bot asks here, in the server's words. */
  reason?: string
}

/** What is stored and what goes, whole, with why the bot asks here. */
export function KeepRequest({ tool, args, reason }: KeepRequestProps) {
  const change = keepChange(tool, args)
  const why = [
    reason,
    'Every later chat with this bot can use what it keeps, so approve it only if you want it.',
  ]
  return (
    <li className="rounded-md border border-amber-500/40 bg-background/60 p-2 dark:border-amber-600/40">
      <p className="text-xs font-medium text-foreground">
        {change?.headline ?? 'Change what it keeps'}
      </p>
      <p className="mt-1 text-xs text-muted-foreground">
        {change
          ? why.filter(Boolean).join(' ')
          : 'What would change did not arrive, so it cannot be approved. Reject it and ask again.'}
      </p>
      {change?.keeps && (
        <WholeText
          value={change.keeps}
          what={
            change.until ? `new ${change.what}, kept until ${change.until}` : `new ${change.what}`
          }
        />
      )}
      {change?.goes && (
        <>
          <WholeText
            value={change.goes}
            what={change.what === 'skill' ? 'skill as it is now' : 'text that goes'}
          />
          {change.more > 0 && (
            <p className="mt-1 text-[11px] text-muted-foreground">{`and ${change.more} more`}</p>
          )}
        </>
      )}
    </li>
  )
}
