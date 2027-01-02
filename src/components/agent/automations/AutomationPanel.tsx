import { Loader2, Pause, Pencil, Play, RotateCcw, Trash2, X } from 'lucide-react'
import { useState } from 'react'
import type { Routine, RoutineRun, ScriptShown } from '@/api/agentRoutines'
import { FlowWebhookReachability } from '@/components/desktop/FlowWebhookReachability'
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
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import {
  CODE_UNREAD,
  chartWords,
  codeIsUnread,
  durationLabel,
  PLACES_NO_ORDERS,
  scriptShown,
  TIME_LIMIT,
} from '@/lib/agent/automationCode'
import {
  aiRunsLine,
  checkLine,
  comesDueLine,
  comesDuePastLimit,
  istWhen,
  KIND_WORD,
  nextTimesLabel,
  orderLines,
  problemOf,
  reportChatOf,
  reportLines,
  reportWords,
  runFailed,
  runLine,
  STATE_WORD,
  stateOf,
  tradesOnItsOwn,
  undoneFields,
  WAITING_LINE,
  waitsFor,
} from '@/lib/agent/automations'
import { reachedLimit, useChatTitle, useRoutineRuns } from '@/lib/agent/routines'
import { cn } from '@/lib/utils'
import { CopyButton } from '../config/CopyButton'
import { WholeCode } from '../WholeCode'
import { DeleteAutomationDialog, GroupHeading, QueuedLine, StatusMark } from './parts'
import { ReadCodeDialog } from './ReadCodeDialog'

const RUNS_SHOWN = 10

export interface PanelActions {
  /** Its switch, as asked while a change is on its way. */
  on: boolean
  switching: boolean
  starting: boolean
  undoing: boolean
  replacing: boolean
  refusal: string | null
  onRun: () => void
  onToggle: (enabled: boolean) => void
  /** The trader read its code and said yes to it: it is turned on. */
  onApproveCode: (script: ScriptShown) => void
  onEdit: () => void
  onUndo: () => void
  onDelete: () => void
  onReplaceAddress: () => void
  onOpenChat: (conversationId: number) => void
}

interface AutomationPanelProps extends PanelActions {
  routine: Routine
  /** A webhook address, the one time it is shown. */
  address: string | null
  onAddressDone: () => void
  /** Closes the panel where it sits beside the list; a sheet has its own close. */
  onClose?: () => void
}

/** One automation's card: its rule, next runs, AI runs today, settings, address, recent runs and actions. */
export function AutomationPanel(props: AutomationPanelProps) {
  const { routine, address, onAddressDone, onClose } = props
  const state = stateOf(routine)
  const problem = problemOf(routine)
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3 [--tw-border-style:var(--rule-style)]">
        <div className="min-w-0 flex-1">
          <h2 className="text-lg font-semibold break-words text-foreground">{routine.name}</h2>
          <p className="text-sm text-text-2">{routine.described}</p>
        </div>
        {onClose ? (
          <Button type="button" variant="ghost" size="icon-sm" aria-label="Close" onClick={onClose}>
            <X aria-hidden />
          </Button>
        ) : null}
      </div>
      <div className="min-h-0 flex-1 space-y-6 overflow-y-auto px-4 py-4">
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <StatusMark state={state} />
          <span className="font-medium">{STATE_WORD[state]}</span>
          {problem ? <span className="text-loss">{problem}</span> : null}
          <Badge variant="outline">{KIND_WORD[routine.kind]}</Badge>
        </div>
        <QueuedLine routine={routine} className="text-sm" />
        {routine.delivery_error ? (
          <p className="text-sm text-loss">
            A result could not be sent on ({routine.delivery_error}). Its run still counts as done;
            fix the channel on the Alerts page, or choose another in Edit.
          </p>
        ) : null}
        <When routine={routine} />
        {routine.kind === 'code' ? null : (
          <section aria-label="AI runs" className="space-y-1">
            <GroupHeading>AI runs</GroupHeading>
            <p className="text-sm tabular-nums">{aiRunsLine(routine)}</p>
            <AiRunsNote routine={routine} />
          </section>
        )}
        <Settings routine={routine} />
        {routine.trigger === 'webhook' ? (
          <AddressSection
            address={address}
            replacing={props.replacing}
            onDone={onAddressDone}
            onReplace={props.onReplaceAddress}
          />
        ) : null}
        <WhatRuns routine={routine} />
        <ItsCode routine={routine} switching={props.switching} onApprove={props.onApproveCode} />
        <LastFound run={routine.last_run} />
        <RecentRuns routine={routine} onOpenChat={props.onOpenChat} />
        {props.refusal ? (
          <p role="alert" className="text-sm text-loss">
            {props.refusal}
          </p>
        ) : null}
      </div>
      <Actions {...props} state={state} />
    </div>
  )
}

function AiRunsNote({ routine }: { routine: Routine }) {
  if (reachedLimit(routine)) {
    return (
      <p className="text-xs text-loss">
        It reached its limit today, so its other runs today are skipped. It runs again tomorrow.
      </p>
    )
  }
  if (routine.kind === 'check') {
    return (
      <p className="text-xs text-muted-foreground">
        Only runs where its check wakes the bot count. Run now is not counted.
      </p>
    )
  }
  if (routine.runs_per_day !== null && comesDuePastLimit(routine)) {
    return (
      <p className="text-xs text-muted-foreground">
        {`It ${comesDueLine(routine.runs_per_day, routine.ai_runs_per_day)}`}
      </p>
    )
  }
  return <p className="text-xs text-muted-foreground">Run now is not counted.</p>
}

/** Its code and the chart that runs on, and why it does not run where the trader has yet to read it. */
function ItsCode({
  routine,
  switching,
  onApprove,
}: {
  routine: Routine
  switching: boolean
  onApprove: (script: ScriptShown) => void
}) {
  const [reading, setReading] = useState(false)
  const { code, chart } = routine
  if (code === null || chart === null) return null
  return (
    <section aria-label="Its code" className="space-y-2">
      <GroupHeading>Its code</GroupHeading>
      <p className="text-sm break-words">
        {`On ${chartWords(chart)}. At most ${routine.time_limit ?? TIME_LIMIT} seconds a run.`}
      </p>
      {codeIsUnread(routine) ? (
        <div className="space-y-2">
          <p className="text-sm text-loss">{CODE_UNREAD}</p>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={switching}
            onClick={() => setReading(true)}
          >
            Read it and let it run
          </Button>
        </div>
      ) : null}
      <WholeCode code={code} what="code" />
      <p className="text-xs text-muted-foreground">{PLACES_NO_ORDERS}</p>
      {reading ? (
        <ReadCodeDialog
          name={routine.name}
          script={scriptShown(code, chart)}
          runs={routine.described}
          timeLimit={routine.time_limit ?? 0}
          wakes={routine.kind === 'check'}
          yes="Let it run"
          onYes={(script) => {
            setReading(false)
            onApprove(script)
          }}
          onClose={() => setReading(false)}
        />
      ) : null}
    </section>
  )
}

/** What its code found last, and how long that took. */
function LastFound({ run }: { run: RoutineRun | null }) {
  if (!run || (run.output === null && run.duration_ms === null)) return null
  const took = run.duration_ms === null ? '' : `, in ${durationLabel(run.duration_ms)}`
  return (
    <section aria-label="What its code found last" className="space-y-2">
      <GroupHeading>{`What its code found last, ${istWhen(run.scheduled_for)}${took}`}</GroupHeading>
      {run.output ? (
        <p className="rounded-md border border-line bg-raised p-3 text-sm whitespace-pre-wrap wrap-anywhere">
          {run.output}
        </p>
      ) : (
        <p className="text-sm text-muted-foreground">Nothing new.</p>
      )}
    </section>
  )
}

/** The check it makes, and what its bot is asked; for code, what it is for. */
function WhatRuns({ routine }: { routine: Routine }) {
  const check = checkLine(routine)
  if (routine.kind === 'code') {
    return routine.task ? (
      <section aria-label="What it does" className="space-y-1">
        <GroupHeading>What it does</GroupHeading>
        <p className="text-sm leading-relaxed break-words whitespace-pre-wrap">{routine.task}</p>
      </section>
    ) : null
  }
  return (
    <>
      {check ? (
        <section aria-label="Its check" className="space-y-2">
          <GroupHeading>Its check</GroupHeading>
          <p className="text-sm break-words">{check}</p>
        </section>
      ) : null}
      <section aria-label="Instructions" className="space-y-1">
        <GroupHeading>
          {check ? 'When the check wakes it, the bot is asked' : 'Each run is asked'}
        </GroupHeading>
        <p className="text-sm leading-relaxed break-words whitespace-pre-wrap">{routine.task}</p>
      </section>
    </>
  )
}

function When({ routine }: { routine: Routine }) {
  const ahead = routine.trigger === 'schedule' && !routine.done && !routine.waiting
  return (
    <section aria-label="When it runs" className="space-y-1">
      <GroupHeading>{ahead ? nextTimesLabel(routine) : 'When it runs'}</GroupHeading>
      <WhenBody routine={routine} />
    </section>
  )
}

function WhenBody({ routine }: { routine: Routine }) {
  if (routine.done) {
    return <p className="text-sm">Its time has passed. Edit it to pick a new time.</p>
  }
  if (routine.waiting) return <p className="text-sm">{WAITING_LINE}</p>
  if (routine.trigger !== 'schedule') return <p className="text-sm">{waitsFor(routine)}</p>
  return <NextTimes times={routine.next_runs} />
}

function NextTimes({ times }: { times: readonly string[] }) {
  if (times.length === 0) return <p className="text-sm">Nothing ahead.</p>
  return (
    <ol aria-label="Next runs" className="space-y-1">
      {times.map((time) => (
        <li key={time} className="font-mono text-xs leading-5 tabular-nums">
          {istWhen(time)}
        </li>
      ))}
    </ol>
  )
}

function orderWords(routine: Routine): string {
  if (tradesOnItsOwn(routine)) return 'Trades on its own'
  return routine.options.trading_enabled
    ? 'Offers orders, each for you to approve'
    : 'Offers no orders'
}

function settingWords(routine: Routine, chatTitle: string | null): string[] {
  if (routine.kind === 'code') return ['Places no orders', ...reportWords(routine, chatTitle)]
  return [
    routine.options.web_search ? 'Searches the web' : 'No web search',
    orderWords(routine),
    ...reportWords(routine, chatTitle),
  ]
}

function Settings({ routine }: { routine: Routine }) {
  const shown = settingWords(routine, useChatTitle(reportChatOf(routine)))
  return (
    <section aria-label="Settings" className="space-y-2">
      <GroupHeading>Settings</GroupHeading>
      <div className="flex flex-wrap gap-2">
        {shown.map((label) => (
          <Badge key={label} variant="secondary">
            {label}
          </Badge>
        ))}
      </div>
    </section>
  )
}

function AddressSection({
  address,
  replacing,
  onDone,
  onReplace,
}: {
  address: string | null
  replacing: boolean
  onDone: () => void
  onReplace: () => void
}) {
  const [confirming, setConfirming] = useState(false)
  return (
    <section aria-label="Webhook address" className="space-y-2">
      <GroupHeading>Its address</GroupHeading>
      {address ? (
        <div className="space-y-2 rounded-md border border-line bg-raised p-3">
          <p className="text-sm font-medium">Copy this address now: it is shown only this once.</p>
          <Input
            readOnly
            value={address}
            aria-label="Webhook address"
            className="font-mono text-xs"
            onFocus={(event) => event.currentTarget.select()}
          />
          <p className="text-xs text-muted-foreground">
            Paste it into TradingView, Chartink or any app that sends webhooks. Anyone who has it
            can start this automation, so keep it private.
          </p>
          <FlowWebhookReachability webhookUrl={address} compact />
          <div className="flex items-center gap-2">
            <CopyButton text={address} label="Copy address" />
            <Button type="button" size="sm" variant="ghost" onClick={onDone}>
              Done
            </Button>
          </div>
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">
          The address was shown once, when it was made. Replace it to get a new one.
        </p>
      )}
      <p className="text-xs text-muted-foreground">
        While it is paused, or you are signed out, a call starts nothing: its sender is told that
        the address is unknown.
      </p>
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={replacing}
        onClick={() => setConfirming(true)}
      >
        {replacing ? <Loader2 className="animate-spin" aria-hidden /> : null}
        Replace address
      </Button>
      <AlertDialog open={confirming} onOpenChange={setConfirming}>
        <AlertDialogContent role="alertdialog">
          <AlertDialogHeader>
            <AlertDialogTitle>Replace its address?</AlertDialogTitle>
            <AlertDialogDescription>
              The old address stops working at once. Paste the new one into every app that calls it.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep it</AlertDialogCancel>
            <AlertDialogAction onClick={onReplace}>Replace address</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  )
}

function RunLine({ text, failed }: { text: string; failed: boolean }) {
  return (
    <span className={cn('block text-xs', failed ? 'text-loss' : 'text-muted-foreground')}>
      {text}
    </span>
  )
}

/** What a run placed on its own, above how it reported. */
function RunOrders({ run }: { run: RoutineRun }) {
  const lines = orderLines(run)
  if (lines.length === 0) return null
  return (
    <>
      <span className="block text-xs text-foreground">Placed on its own, nobody was asked:</span>
      {lines.map(({ key, text, failed }) => (
        <RunLine key={key} text={text} failed={failed} />
      ))}
    </>
  )
}

function RecentRuns({
  routine,
  onOpenChat,
}: {
  routine: Routine
  onOpenChat: (conversationId: number) => void
}) {
  const { runs, loading, error } = useRoutineRuns(routine.id)
  return (
    <section aria-label="Recent runs" className="space-y-2">
      <GroupHeading>Recent runs</GroupHeading>
      {loading ? (
        <Skeleton className="h-5 w-full" />
      ) : error ? (
        <p className="text-sm text-loss">{error}</p>
      ) : runs.length === 0 ? (
        <p className="text-sm text-muted-foreground">It has not run yet.</p>
      ) : (
        <ul className="space-y-2">
          {runs.slice(0, RUNS_SHOWN).map((run) => {
            const chat = run.conversation_id
            return (
              <li key={run.id} className="flex items-center justify-between gap-2 text-sm">
                <div className={cn('min-w-0', runFailed(run) && 'text-loss')}>
                  {runLine(run)}
                  {run.outcome && run.status !== 'started' ? (
                    <span className="block text-xs text-muted-foreground">{run.outcome}</span>
                  ) : null}
                  <RunOrders run={run} />
                  {reportLines(run).map((line) => (
                    <RunLine key={line.text} {...line} />
                  ))}
                </div>
                {chat !== null ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="shrink-0"
                    aria-label={`See run of ${routine.name}, ${istWhen(run.scheduled_for)}`}
                    onClick={() => onOpenChat(chat)}
                  >
                    See run
                  </Button>
                ) : null}
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}

function Actions(props: AutomationPanelProps & { state: ReturnType<typeof stateOf> }) {
  const { routine, state } = props
  const [deleting, setDeleting] = useState(false)
  const undoable = routine.undo !== null
  return (
    <div className="grid grid-cols-2 gap-2 border-t border-line px-4 py-3 [--tw-border-style:var(--rule-style)] max-md:[&_button]:h-11">
      {/* Secondary: New automation stays the page's one primary. */}
      <Button type="button" variant="secondary" disabled={props.starting} onClick={props.onRun}>
        {props.starting ? <Loader2 className="animate-spin" aria-hidden /> : <Play aria-hidden />}
        {routine.trigger === 'schedule' ? 'Run now' : 'Test run'}
      </Button>
      {state === 'done' ? null : (
        <Button
          type="button"
          variant="outline"
          disabled={props.switching}
          onClick={() => props.onToggle(!props.on)}
        >
          {props.on ? <Pause aria-hidden /> : <Play aria-hidden />}
          {props.on ? 'Pause' : 'Resume'}
        </Button>
      )}
      <Button type="button" variant="outline" onClick={props.onEdit}>
        <Pencil aria-hidden />
        Edit
      </Button>
      <Button
        type="button"
        variant="outline"
        disabled={!undoable || props.undoing}
        title={
          undoable
            ? `Puts back ${undoneFields(routine.undo ?? [])} as it was before your last change here.`
            : 'Nothing to undo: its last change was not made on this page.'
        }
        onClick={props.onUndo}
      >
        {props.undoing ? (
          <Loader2 className="animate-spin" aria-hidden />
        ) : (
          <RotateCcw aria-hidden />
        )}
        Undo
      </Button>
      <Button
        type="button"
        variant="danger-outline"
        className="col-span-2"
        onClick={() => setDeleting(true)}
      >
        <Trash2 aria-hidden />
        Delete
      </Button>
      <DeleteAutomationDialog
        routine={routine}
        open={deleting}
        onOpenChange={setDeleting}
        onDelete={props.onDelete}
      />
    </div>
  )
}
