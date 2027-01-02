/**
 * What a chat used, as the chat reads it from its own steps.
 *
 * The web's file also reads a connector tool's own view (MCP apps), which the
 * desktop does not draw.
 */

import type { ToolCall } from '@/api/agent'

/** OpenAlgo's tools that reach a connector, each naming it in `server`. */
const CONNECTOR_TOOLS = new Set(['call_mcp_tool', 'request_mcp_action', 'list_mcp_tools'])

/** The engines' own web tools and OpenAlgo's, lower-cased. The web's list lacks web_research. */
const WEB_TOOLS = new Set(['web_search', 'websearch', 'web_research', 'web_fetch', 'webfetch'])

const SKILL_TOOLS = new Set(['get_skill_instructions', 'get_skill_reference'])

function stringArg(tool: ToolCall, key: string): string | null {
  const value = tool.args?.[key]
  return typeof value === 'string' && value.trim() ? value.trim() : null
}

/** The connector a step reached, by key, or null for a step that reached none. */
export function connectorOf(tool: ToolCall): string | null {
  return CONNECTOR_TOOLS.has(tool.name) ? stringArg(tool, 'server') : null
}

/** What one chat used, by kind, each name once in first-use order. */
export interface UsedInChat {
  /** Connector keys. */
  connectors: string[]
  skills: string[]
  web: boolean
}

/**
 * What a chat's own steps used: the connectors its calls reached, the skills
 * it read and whether it searched or read the web. A step that failed or ran
 * nothing used nothing.
 *
 * @param turns - Each turn's tool calls, in order.
 */
export function usedInChat(turns: ReadonlyArray<readonly ToolCall[]>): UsedInChat {
  const connectors = new Set<string>()
  const skills = new Set<string>()
  let web = false
  for (const tools of turns) {
    for (const tool of tools) {
      if (tool.ok !== true) continue
      const server = connectorOf(tool)
      if (server) {
        connectors.add(server)
        continue
      }
      if (SKILL_TOOLS.has(tool.name)) {
        const skill = stringArg(tool, 'skill_name')
        if (skill) skills.add(skill)
        continue
      }
      if (WEB_TOOLS.has(tool.name.toLowerCase())) web = true
    }
  }
  return {
    connectors: [...connectors],
    skills: [...skills],
    web,
  }
}

/** Whether a chat used anything worth listing. */
export function usedAnything(used: UsedInChat): boolean {
  return used.connectors.length > 0 || used.skills.length > 0 || used.web
}
