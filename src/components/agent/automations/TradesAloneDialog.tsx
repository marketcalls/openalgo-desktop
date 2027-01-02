// Desktop: what the trader reads before an automation may trade on its own: what
// it does, when and with which bot, how much it can do at most, and when they are
// still asked. Nobody is asked about its orders after that, so the server reads
// its name and its task here as it reads them for a save, and writes out what
// nobody would see in them.

import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { agentErrorMessage, agentQueryKeys, getSettings } from '@/api/agent'
import { type RoutineTexts, readRoutineTexts, routineKeys } from '@/api/agentRoutines'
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
import { type AutomationDraft, scheduleOf } from '@/lib/agent/automationDraft'
import { orderLimitLines } from '@/lib/agent/orderLimits'
import { useSchedulePreview } from '@/lib/agent/routines'
import {
  bulkLine,
  chatLimitLine,
  LASTS_MINUTES,
  mostLine,
  ON_TIME_MINUTES,
} from '@/lib/agent/tradesAlone'

const WHEN_YOU_ARE_ASKED = [
  `In a run that you start yourself, in one that starts more than ${ON_TIME_MINUTES} minutes late, and ${LASTS_MINUTES} minutes after a run's time, so that it does not act on old prices.`,
  'Once a run has read anything from outside OpenAlgo: a web page, a search result, a connector or a file.',
]

const WHAT_ELSE_HOLDS = [
  'The kill switch, Semi-Auto and analyzer mode hold as for every order. An order whose price, or whose funds for a buy, cannot be read is not sent.',
  'If your broker does not answer an order, the run ends and tells you to check the order book. The order is not sent again.',
  'Pause this automation, Pause all or the kill switch stops it at once. If a bot changes what the automation does, this switch turns itself off.',
]

const NO_NAME = 'Give it a name first.'
const NO_TASK = 'Write what it does each run first, so that you can read here what you say yes to.'
const NO_TEXTS =
  'Its task could not be read, so this cannot be turned on now. Close this and try again.'
const NO_TIME = 'Choose when it runs first: its schedule cannot be read.'
const NO_LIMITS =
  'Your order limits could not be read, so this cannot be turned on now. Close this and try again.'

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-1.5">
      <h3 className="text-sm font-medium">{title}</h3>
      {children}
    </section>
  )
}

function Lines({ lines }: { lines: readonly string[] }) {
  return (
    <ul className="list-disc space-y-1.5 pl-5 text-sm">
      {lines.map((line) => (
        <li key={line}>{line}</li>
      ))}
    </ul>
  )
}

/** Its name and task as the server reads them, and why there can be no yes to them. */
function useTexts(
  id: number | null,
  { name, task }: AutomationDraft
): { texts: RoutineTexts | null; lacks: string | null } {
  const asked = { id, name, task }
  const read = useQuery({
    queryKey: routineKeys.texts(asked),
    queryFn: () => readRoutineTexts(asked),
    enabled: task.trim() !== '' && name.trim() !== '',
    retry: false,
    // What a bot changed since the last look is read again.
    gcTime: 0,
  })
  if (!task.trim()) return { texts: null, lacks: NO_TASK }
  if (!name.trim()) return { texts: null, lacks: NO_NAME }
  if (read.isError) return { texts: null, lacks: agentErrorMessage(read.error, NO_TEXTS) }
  return { texts: read.data ?? null, lacks: read.data?.refused ?? null }
}

interface TradesAloneDialogProps {
  draft: AutomationDraft
  /** The automation being changed; null for a new one. */
  routineId: number | null
  botName: string
  open: boolean
  onOpenChange: (open: boolean) => void
  onYes: () => void
}

/** Asks whether an automation may trade on its own; a yes needs all of it to be there to read. */
export function TradesAloneDialog({ open, onOpenChange, ...asked }: TradesAloneDialogProps) {
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent
        role="alertdialog"
        className="flex max-h-[90dvh] flex-col sm:max-w-[560px]"
      >
        <Asked {...asked} />
      </AlertDialogContent>
    </AlertDialog>
  )
}

function Asked({
  draft,
  routineId,
  botName,
  onYes,
}: Omit<TradesAloneDialogProps, 'open' | 'onOpenChange'>) {
  const untimed = draft.preset === 'custom' && !draft.text.trim()
  const schedule = useSchedulePreview(untimed ? null : scheduleOf(draft))
  const settings = useQuery({ queryKey: agentQueryKeys.settings(), queryFn: getSettings })
  const preview = schedule.state === 'shown' ? schedule.preview : null
  const limits = settings.data?.data ?? null
  const { texts, lacks: textsLack } = useTexts(routineId, draft)
  const lacks = [
    textsLack,
    untimed || schedule.state === 'refused' ? NO_TIME : null,
    settings.isError && !limits ? NO_LIMITS : null,
  ].filter((why) => why !== null)
  return (
    <>
      <AlertDialogHeader>
        <AlertDialogTitle>Let this automation trade on its own?</AlertDialogTitle>
        <AlertDialogDescription>
          When its schedule starts it, its bot places, changes and cancels orders and nobody is
          asked, also while you are away. Unless analyzer mode is on or its bot trades in the
          sandbox, these are real orders with real money.
        </AlertDialogDescription>
      </AlertDialogHeader>
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto">
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
          {texts ? (
            <>
              <dt className="text-muted-foreground">Name</dt>
              <dd className="wrap-anywhere">{texts.name}</dd>
            </>
          ) : null}
          <dt className="text-muted-foreground">Bot</dt>
          <dd>{botName}</dd>
          <dt className="text-muted-foreground">When</dt>
          <dd>{preview?.described ?? (lacks.includes(NO_TIME) ? 'Not set' : 'Reading')}</dd>
        </dl>
        {texts ? (
          <Part title="Its whole task, which a bot may have written">
            <p className="rounded-md border bg-muted p-3 text-sm whitespace-pre-wrap wrap-anywhere">
              {texts.task}
            </p>
          </Part>
        ) : null}
        {preview && limits ? (
          <Part title="What it can do at most">
            <Lines
              lines={[
                mostLine(preview, draft.aiRunsPerDay),
                chatLimitLine(limits),
                ...orderLimitLines(limits),
                bulkLine(limits),
              ]}
            />
          </Part>
        ) : null}
        <Part title="When you are still asked">
          <Lines lines={WHEN_YOU_ARE_ASKED} />
        </Part>
        <Part title="What else holds">
          <Lines lines={WHAT_ELSE_HOLDS} />
        </Part>
      </div>
      {lacks.map((why) => (
        <p key={why} role="alert" className="text-sm text-loss">
          {why}
        </p>
      ))}
      <AlertDialogFooter>
        <AlertDialogCancel>Keep asking me</AlertDialogCancel>
        <AlertDialogAction
          disabled={lacks.length > 0 || !texts || !preview || !limits}
          onClick={onYes}
        >
          Let it trade on its own
        </AlertDialogAction>
      </AlertDialogFooter>
    </>
  )
}
