/**
 * The calls that wait on the trader, drawn the same wherever they are answered
 * (the chat's approval card, the Inbox), so what they approve is what they
 * read: an order in a trader's words, a save's whole text, a change to what a
 * bot keeps or to an automation, what is sent to a connector.
 */

import type { ConfirmRequirement } from '@/api/agent'
import { approvalCard } from '@/lib/agent/approvalCards'
import { automationRequest, isAutomationTool } from '@/lib/agent/automationRequests'
import { connectorRequest, isConnectorRequest } from '@/lib/agent/connectorRequest'
import { isKeepTool, keepChange } from '@/lib/agent/keeps'
import { isSaveTool, shownWhole } from '@/lib/agent/saves'
import { AutomationRequest } from './AutomationRequest'
import { ConnectorRequestCard } from './ConnectorRequestCard'
import { KeepRequest } from './KeepRequest'
import { OrderApproval } from './OrderApproval'
import { SaveRequest } from './SaveRequest'

const NO_CARD =
  'OpenAlgo cannot say here what this would do, so it cannot be approved. Reject it, or reload this page and look again.'

/** One waiting call, as the stream's confirm frame and the Inbox's item carry it. */
export type WaitingCall = Pick<
  ConfirmRequirement,
  'id' | 'tool_call_id' | 'tool_name' | 'args' | 'missing' | 'reason'
>

/** Whether any of the calls would place, change or cancel an order. */
export function placesOrders(calls: readonly WaitingCall[]): boolean {
  return calls.some(
    ({ tool_name }) =>
      !isSaveTool(tool_name) &&
      !isKeepTool(tool_name) &&
      !isAutomationTool(tool_name) &&
      !isConnectorRequest(tool_name)
  )
}

/**
 * What of the calls did not arrive.
 *
 * A call missing a required argument would be approved as an order with no
 * symbol or quantity, and refused by the tool only after the approval. The
 * server names what is missing from the tool's own signature, so a tool that
 * takes no arguments at all (cancel every order, close every position) is not
 * mistaken for one whose details were lost. A save and an automation say on
 * their own card what they could not show.
 */
function missingOf(calls: readonly WaitingCall[]): string[] {
  return calls
    .filter(({ tool_name }) => !isSaveTool(tool_name) && !isAutomationTool(tool_name))
    .flatMap((call) => call.missing ?? [])
}

/** Whether something of the calls is not on the card, so none of them may be approved. */
export function lacksDetails(calls: readonly WaitingCall[]): boolean {
  return (
    missingOf(calls).length > 0 ||
    calls.some(
      ({ tool_name, args, missing }) =>
        approvalCard(tool_name) === null ||
        (isSaveTool(tool_name) && !shownWhole(tool_name, args ?? {}, missing ?? [])) ||
        (isKeepTool(tool_name) && keepChange(tool_name, args ?? {}) === null) ||
        (isAutomationTool(tool_name) &&
          ((missing ?? []).length > 0 || automationRequest(args ?? {}) === null)) ||
        (isConnectorRequest(tool_name) && connectorRequest(args ?? {}) === null)
    )
  )
}

interface WaitingCallsProps {
  calls: readonly WaitingCall[]
  /** The run they wait in: a smart order's card records the position it shows for it. */
  runId?: string
  /** What is approved goes to the sandbox, whatever mode the app is in. */
  toSandbox: boolean
}

/** Every waiting call of one run, and what of them did not arrive. */
export function WaitingCalls({ calls, runId, toSandbox }: WaitingCallsProps) {
  const missing = missingOf(calls)
  return (
    <>
      <ul className="space-y-1">
        {calls.map((call) =>
          isSaveTool(call.tool_name) ? (
            <SaveRequest
              key={call.id || call.tool_call_id}
              tool={call.tool_name}
              args={call.args ?? {}}
              missing={call.missing ?? []}
              reason={call.reason}
            />
          ) : isKeepTool(call.tool_name) ? (
            <KeepRequest
              key={call.id || call.tool_call_id}
              tool={call.tool_name}
              args={call.args ?? {}}
              reason={call.reason}
            />
          ) : isAutomationTool(call.tool_name) ? (
            <AutomationRequest
              key={call.id || call.tool_call_id}
              args={call.args ?? {}}
              missing={call.missing ?? []}
              reason={call.reason}
            />
          ) : isConnectorRequest(call.tool_name) ? (
            <ConnectorRequestCard
              key={call.id || call.tool_call_id}
              args={call.args ?? {}}
              reason={call.reason}
            />
          ) : (
            <li
              key={call.id || call.tool_call_id}
              className="rounded-md border border-amber-500/40 bg-background/60 p-2 dark:border-amber-600/40"
            >
              {/* Desktop (D-047): the order in a trader's words, not the tool name and JSON. */}
              <OrderApproval requirement={call} runId={runId} toSandbox={toSandbox} />
              {approvalCard(call.tool_name) === null && (
                <p className="mt-1 text-xs text-amber-900 dark:text-amber-200">{NO_CARD}</p>
              )}
            </li>
          )
        )}
      </ul>
      {missing.length > 0 && (
        <p className="text-xs text-amber-900 dark:text-amber-200">
          Some details did not arrive ({missing.join(', ')}), so this cannot be approved. Reject it
          and ask again.
        </p>
      )}
    </>
  )
}
