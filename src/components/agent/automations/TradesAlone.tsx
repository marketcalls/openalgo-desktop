// Desktop: the switch that lets an automation trade on its own (the web's
// "May trade on its own"). It is the only way an order of a bot's is placed with
// nobody asked.

import { useState } from 'react'
import type { AutomationDraft } from '@/lib/agent/automationDraft'
import { LASTS_MINUTES, ON_TIME_MINUTES, ORDER_CALLS } from '@/lib/agent/tradesAlone'
import { SwitchField } from './parts'
import { TradesAloneDialog } from './TradesAloneDialog'

const HINT = `Its scheduled runs place, change and cancel orders without asking you, up to ${ORDER_CALLS} a run. You are asked as before in a run that you start, in one that starts more than ${ON_TIME_MINUTES} minutes late, ${LASTS_MINUTES} minutes after a run's time, and once a run has read anything from outside OpenAlgo.`

const READS_THE_WEB =
  'It may also search the web: once a run has read a search result or a page, its orders wait for you. Turn off "May search the web" if its orders should not wait.'

const HOLDS_A_FILE =
  'Off, because this bot holds something that came from a file you imported, and that may ask for orders. Each of its orders waits for you. An automation of a bot you made here can have this switch.'

function hintOf(holdsAFile: boolean, searchesTheWeb: boolean): string {
  if (holdsAFile) return HOLDS_A_FILE
  return searchesTheWeb ? `${HINT} ${READS_THE_WEB}` : HINT
}

/**
 * "May trade on its own": off at once, and on only after the dialog is answered with yes. A bot
 * that holds something from a file cannot have it, and the switch says why.
 */
export function TradesAloneSwitch({
  draft,
  routineId,
  botName,
  holdsAFile,
  onChange,
}: {
  draft: AutomationDraft
  /** The automation being changed; null for a new one. */
  routineId: number | null
  botName: string
  holdsAFile: boolean
  onChange: (on: boolean) => void
}) {
  const [asking, setAsking] = useState(false)
  const on = draft.tradesAlone
  return (
    <>
      <SwitchField
        label="May trade on its own"
        hint={hintOf(holdsAFile, draft.webSearch)}
        checked={on}
        disabled={holdsAFile && !on}
        onChange={(wanted) => (wanted ? setAsking(true) : onChange(false))}
      />
      <TradesAloneDialog
        draft={draft}
        routineId={routineId}
        botName={botName}
        open={asking}
        onOpenChange={setAsking}
        onYes={() => onChange(true)}
      />
    </>
  )
}
