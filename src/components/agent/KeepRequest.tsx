// Desktop-only: one change to what a bot keeps, waiting for the trader.

import { keepChange } from '@/lib/agent/keeps'

const QUOTE =
  'mt-1 rounded-md border bg-muted p-2 font-mono text-[11px] leading-relaxed whitespace-pre-wrap wrap-anywhere text-foreground'

/** What is stored and what goes, whole, with why the bot asks here. */
export function KeepRequest({ args }: { args: Record<string, unknown> }) {
  const change = keepChange(args)
  return (
    <li className="rounded-md border border-amber-500/40 bg-background/60 p-2 dark:border-amber-600/40">
      <p className="text-xs font-medium text-foreground">
        {change?.headline ?? 'Change its memory'}
      </p>
      <p className="mt-1 text-xs text-muted-foreground">
        {change
          ? 'This chat has read a web page, a file or a connector, which may have asked for this. Every later chat with this bot reads what it keeps, so approve it only if you want it.'
          : 'What would change did not arrive, so it cannot be approved. Reject it and ask again.'}
      </p>
      {change?.keeps && (
        <>
          <p className="mt-2 text-[11px] text-muted-foreground">
            {change.until ? `Saves, until ${change.until}:` : 'Saves:'}
          </p>
          <p className={QUOTE}>{change.keeps}</p>
        </>
      )}
      {change && change.goes.length > 0 && (
        <>
          <p className="mt-2 text-[11px] text-muted-foreground">Goes:</p>
          <p className={`${QUOTE} max-h-48 overflow-auto`}>{change.goes.join('\n')}</p>
          {change.more > 0 && (
            <p className="mt-1 text-[11px] text-muted-foreground">{`and ${change.more} more`}</p>
          )}
        </>
      )}
    </li>
  )
}
