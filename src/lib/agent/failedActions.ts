import type { ToolCall } from '@/api/agent'
import { isAutomationTool } from './automationRequests'
import { isConnectorRequest } from './connectorRequest'
import { isKeepTool } from './keeps'
import { isSaveTool, savedField } from './saves'
import { toolStepLabel } from './toolStepLabel'

/**
 * The server's word on what became of a call, from a `tool_end` frame or a
 * stored call, as the fields a `ToolCall` keeps.
 */
export function failureOf(source: {
  loaded?: unknown
  failed?: unknown
  reason?: unknown
  unclear?: unknown
}): Pick<ToolCall, 'loaded' | 'failed' | 'reason' | 'unclear'> {
  if (source.loaded === true) return { loaded: true }
  if (source.unclear === true) return { unclear: true }
  if (source.failed !== true) return {}
  return typeof source.reason === 'string' && source.reason
    ? { failed: true, reason: source.reason }
    : { failed: true }
}

export interface FailedAction {
  id: string
  text: string
}

/** Where to look before asking again for what may have been done already. */
function check(tool: ToolCall): string {
  if (tool.name === 'memory_update') return "Look in this bot's memory before you ask for it again."
  if (isKeepTool(tool.name)) {
    return "Look at the skills in this bot's memory before you ask for it again."
  }
  if (isAutomationTool(tool.name)) {
    return 'Look at the Automations page before you ask for it again.'
  }
  if (isConnectorRequest(tool.name)) {
    return 'Look in the connected service before you ask for it again.'
  }
  if (!isSaveTool(tool.name)) {
    return 'Check your order book and positions before you ask for it again.'
  }
  const saved = savedField(tool.name) === 'workflow' ? 'flows' : 'scripts'
  return `Look among your saved ${saved} before you ask for it again.`
}

/**
 * The calls of a turn that would have changed something and did not, or may
 * not have, in plain words. Which calls change something (`ToolCall.writes`)
 * and what became of them are the server's word. They show even while tool
 * steps are hidden: a trader must always see an order, a save or a
 * connector's action that failed.
 *
 * A call nothing is known of is never said to have failed, or the trader
 * places a second order: one the broker gave no clear answer to, and one that
 * had not ended when the answer stopped.
 *
 * @param live - Whether the turn streams: a call without an end still runs.
 */
export function failedActions(tools: readonly ToolCall[], live = false): FailedAction[] {
  const failed: FailedAction[] = []
  for (const tool of tools) {
    if (tool.writes !== true) continue
    const label = toolStepLabel(tool)
    if (tool.unclear === true || (tool.ok === undefined && !live)) {
      failed.push({
        id: tool.id,
        text: `${label} may or may not have gone through. ${check(tool)}`,
      })
    } else if (tool.failed === true) {
      failed.push({
        id: tool.id,
        text: `${label} did not go through. ${tool.reason ?? 'It returned an error.'}`,
      })
    }
  }
  return failed
}
