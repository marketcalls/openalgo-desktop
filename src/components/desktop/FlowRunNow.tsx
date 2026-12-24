import { useState } from 'react'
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
import { buttonVariants } from '@/components/ui/button'
import { readServerMode } from '@/lib/serverMode'
import { cn } from '@/lib/utils'
import type { AppMode } from '@/stores/themeStore'

/**
 * Desktop departure from the web's Flow editor (maintainer, 2026-12-24): there
 * one press of Run Now sends a workflow's real orders. Here Live mode asks
 * first; Analyzer runs at once, since its orders go to the sandbox.
 *
 * What the trader agrees to is a start in one mode. The mode is read from the
 * server at the press and again just before the run, after any save, and a
 * switch in between asks again. The run itself keeps no mode: each order goes
 * where the server's mode says when it is sent, so the texts promise no more.
 * Schedules, webhooks and alerts never ask.
 */

/** The mode a run was agreed in; null when the server could not say. */
export type RunMode = AppMode | null

interface Question {
  mode: RunMode
  /** The mode changed after the trader had already started the run. */
  changed: boolean
}

const WHERE = {
  live: {
    title: ' in Live mode',
    switched: 'The app is in Live mode now, so nothing has run yet. ',
    orders: 'The workflow runs once, now, and can place real orders with your broker.',
    run: 'Run in Live mode',
  },
  analyzer: {
    title: ' in Analyzer mode',
    switched: 'The app is in Analyzer mode now, so nothing has run yet. ',
    orders:
      'The workflow runs once, now, and its orders go to the sandbox for as long as OpenAlgo stays in Analyzer mode.',
    run: 'Run in Analyzer mode',
  },
  unknown: {
    title: '',
    switched: 'Nothing has run yet. ',
    orders:
      'OpenAlgo could not check whether it is in Live or Analyzer mode. In Live mode the workflow can place real orders with your broker.',
    run: 'Run workflow',
  },
} as const

interface RunNowOptions {
  /** The workflow as the editor names it. */
  name: string
  /** Whether the canvas has changes the run saves first. */
  unsaved: boolean
  /** Starts the run the trader agreed to. */
  run: (agreed: RunMode) => void
}

export function useRunNow({ name, unsaved, run }: RunNowOptions) {
  const [reading, setReading] = useState(false)
  const [open, setOpen] = useState(false)
  // Kept while the dialog closes, so its words do not change on the way out.
  const [question, setQuestion] = useState<Question>({ mode: 'live', changed: false })

  const ask = (next: Question) => {
    setQuestion(next)
    setOpen(true)
  }

  const press = async () => {
    setReading(true)
    const mode = await readServerMode()
    setReading(false)
    if (mode === 'analyzer') run(mode)
    else ask({ mode, changed: false })
  }

  /** Asked just before the run is sent: false, with a new question, after a switch. */
  const stillAgreed = async (agreed: RunMode): Promise<boolean> => {
    const mode = await readServerMode()
    if (mode === agreed) return true
    ask({ mode, changed: true })
    return false
  }

  const where = WHERE[question.mode ?? 'unknown']
  const dialog = (
    <AlertDialog open={open} onOpenChange={setOpen}>
      {/* The canvas has keys of its own (Delete, ?), which must not act behind the question. */}
      <AlertDialogContent onKeyDown={(event) => event.stopPropagation()}>
        <AlertDialogHeader>
          <AlertDialogTitle>
            Run {name.trim() || 'this workflow'}
            {where.title}?
          </AlertDialogTitle>
          <AlertDialogDescription>
            {question.changed && where.switched}
            {where.orders}
            {unsaved && ' Your unsaved changes are saved first.'}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel className="max-md:h-11">Cancel</AlertDialogCancel>
          <AlertDialogAction
            onClick={() => {
              // The button stays on screen while the dialog fades: a second
              // click there must not be a second run.
              if (open) run(question.mode)
            }}
            className={cn(
              buttonVariants({
                variant: question.mode === 'analyzer' ? 'default' : 'destructive',
              }),
              'max-md:h-11'
            )}
          >
            {where.run}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )

  return { press, reading, stillAgreed, dialog }
}
