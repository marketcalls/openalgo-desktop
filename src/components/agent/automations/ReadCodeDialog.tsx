// Desktop: what the trader reads before an automation's code may run: the whole
// script, its chart, when it runs and for how long. The yes is for this script
// alone, which the server compares letter for letter; any other is read again.

import { useQuery } from '@tanstack/react-query'
import type { ScriptShown } from '@/api/agentRoutines'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { chartWords, PLACES_NO_ORDERS, readScript, TIME_LIMIT } from '@/lib/agent/automationCode'
import { type ScheduleAsked, useSchedulePreview } from '@/lib/agent/routines'
import { WholeCode } from '../WholeCode'

const NOT_READ = 'The code could not be checked just now. Close this and try again.'
const NO_TIME = 'Choose when it runs first: its schedule cannot be read.'

interface ReadCodeDialogProps {
  name: string
  script: ScriptShown
  /** What starts it: in words, or a schedule the server is asked to put in words. */
  runs: ScheduleAsked | string
  /** Seconds a run may take; 0 for the usual. */
  timeLimit: number
  /** Its alerts wake the bot. */
  wakes: boolean
  /** What the yes does. */
  yes: string
  onYes: (script: ScriptShown) => void
  onClose: () => void
}

/** When it runs, and whether that could be read. */
function useWhen(runs: ScheduleAsked | string) {
  const preview = useSchedulePreview(typeof runs === 'string' ? null : runs)
  if (typeof runs === 'string') return { when: runs, lacks: null }
  if (preview.state === 'shown') return { when: preview.preview.described, lacks: null }
  return preview.state === 'refused'
    ? { when: 'Not set', lacks: NO_TIME }
    : { when: null, lacks: null }
}

/** Asks whether a script may run; a yes needs it compiled and its time read. */
export function ReadCodeDialog(props: ReadCodeDialogProps) {
  const { name, script, timeLimit, wakes, yes, onYes, onClose } = props
  const { when, lacks } = useWhen(props.runs)
  const reading = useQuery({
    queryKey: ['automation-script', script.code, wakes],
    queryFn: () => readScript(script.code, wakes),
    retry: false,
    gcTime: 0,
  })
  const faults = [
    ...(reading.data?.faults ?? []),
    ...(reading.isError ? [NOT_READ] : []),
    ...(lacks ? [lacks] : []),
  ]
  return (
    <AlertDialog open onOpenChange={(open) => (open ? null : onClose())}>
      <AlertDialogContent
        role="alertdialog"
        className="flex max-h-[90dvh] flex-col sm:max-w-[640px]"
      >
        <AlertDialogHeader>
          <AlertDialogTitle>Let this code run?</AlertDialogTitle>
          <AlertDialogDescription>
            Read it first, also where a bot or a file wrote it. OpenAlgo runs it by itself from then
            on. {PLACES_NO_ORDERS}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto">
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
            <dt className="text-muted-foreground">Name</dt>
            <dd className="wrap-anywhere">{name}</dd>
            <dt className="text-muted-foreground">Chart</dt>
            <dd className="wrap-anywhere">{chartWords(script)}</dd>
            <dt className="text-muted-foreground">When</dt>
            <dd>{when ?? 'Reading'}</dd>
            <dt className="text-muted-foreground">Time limit</dt>
            <dd>{timeLimit || TIME_LIMIT} seconds a run</dd>
            <dt className="text-muted-foreground">Then</dt>
            <dd>
              {wakes
                ? 'An alert of it on a new bar wakes the bot.'
                : 'What it finds on a new bar is reported to you.'}
            </dd>
          </dl>
          <WholeCode code={script.code} what="code" />
        </div>
        {faults.length > 0 ? (
          <div role="alert" className="max-h-40 space-y-1 overflow-y-auto text-sm text-loss">
            {faults.map((fault) => (
              <p key={fault}>{fault}</p>
            ))}
          </div>
        ) : null}
        <AlertDialogFooter>
          <AlertDialogCancel>Not now</AlertDialogCancel>
          <AlertDialogAction
            disabled={faults.length > 0 || !reading.data || when === null}
            onClick={() => onYes(script)}
          >
            {yes}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
