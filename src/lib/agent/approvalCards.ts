import { isAutomationTool } from './automationRequests'
import { isConnectorRequest } from './connectorRequest'
import { isKeepTool } from './keeps'
import { isOrderTool } from './orderWords'
import { isSaveTool } from './saves'

/** The cards a call can wait on, each made for what it shows. */
export type ApprovalCard = 'order' | 'save' | 'keep' | 'automation' | 'connector'

/**
 * The card that shows what a tool's call does; null for a tool this page knows
 * nothing of, whose call it cannot put in words and so does not let through.
 */
export function approvalCard(tool: string): ApprovalCard | null {
  if (isSaveTool(tool)) return 'save'
  if (isKeepTool(tool)) return 'keep'
  if (isAutomationTool(tool)) return 'automation'
  if (isConnectorRequest(tool)) return 'connector'
  return isOrderTool(tool) ? 'order' : null
}
