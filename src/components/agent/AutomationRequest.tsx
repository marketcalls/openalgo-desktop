// Desktop: one change to an automation a bot was asked for, waiting for the
// trader (the web's RoutineCodeRequest.tsx, its resume and delete cards).

import { automationRequest, automationUnread } from '@/lib/agent/automationRequests'
import { WholeText } from './SaveRequest'
import { WholeCode } from './WholeCode'

interface AutomationRequestProps {
  args: Record<string, unknown>
  missing: readonly string[]
  /** Why the trader is asked, in the server's words. */
  reason?: string
}

/** The automation as it is stored once approved, and what of it changes. */
export function AutomationRequest({ args, missing, reason }: AutomationRequestProps) {
  const change = missing.length > 0 ? null : automationRequest(args)
  const why = change
    ? [change.effect, reason].filter(Boolean).join(' ')
    : automationUnread(args, missing)
  return (
    <li className="rounded-md border border-amber-500/40 bg-background/60 p-2 dark:border-amber-600/40">
      <p className="text-xs font-medium break-words text-foreground">
        {change?.headline ?? 'Change an automation'}
      </p>
      {why && <p className="mt-1 text-xs text-muted-foreground">{why}</p>}
      {change && (
        <>
          <dl className="mt-1 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 gap-y-0.5 text-xs">
            {change.lines.map(({ label, value, was }) => (
              <div key={label} className="contents">
                <dt className="text-muted-foreground">{label}</dt>
                <dd className="break-words">
                  {value}
                  {was !== null && (
                    <span className="block text-muted-foreground">{`Now: ${was}`}</span>
                  )}
                </dd>
              </div>
            ))}
          </dl>
          {change.task && (
            <WholeText value={change.task} what={change.taskWas === null ? 'task' : 'new task'} />
          )}
          {change.taskWas !== null && <WholeText value={change.taskWas} what="task as it is now" />}
          {change.code && (
            <WholeCode code={change.code.whole} what={change.code.was ? 'new code' : 'code'} />
          )}
          {change.code?.was && <WholeCode code={change.code.was} what="code it has now" />}
        </>
      )}
    </li>
  )
}
