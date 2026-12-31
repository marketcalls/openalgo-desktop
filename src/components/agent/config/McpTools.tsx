/**
 * Desktop: the tools of a connector and which of them the agent can use. It
 * stands where the web has its Permissions tab: with no permission to give
 * yet, a tool is used, waits, or is never offered, as the server says
 * (`src-tauri/src/agent/mcp/registry.rs`, `ToolUse`).
 */

import { useId } from 'react'
import type { McpConnector, McpConnectorTool, McpUnavailableTool } from '@/api/agentMcp'

export const NOT_AVAILABLE_SENTENCE =
  "Reads as a trading or money action. Orders go only through OpenAlgo's own order tools."

export const WAITING_SENTENCE =
  'The service does not mark these as only reading, or their names say they act on something. The agent cannot use them until OpenAlgo can ask you before each call.'

function ToolRow({ tool }: { tool: McpConnectorTool }) {
  return (
    <li className="space-y-0.5 px-4 py-3">
      <p className="text-sm break-words">
        {tool.title || tool.name}
        {tool.title ? (
          <span className="ml-2 font-mono text-xs text-muted-foreground">{tool.name}</span>
        ) : null}
      </p>
      {tool.description ? (
        <p className="line-clamp-2 text-xs break-words text-muted-foreground">{tool.description}</p>
      ) : null}
      {tool.destructive_hint === true ? (
        <p className="text-xs text-warning">Deletes or overwrites</p>
      ) : null}
    </li>
  )
}

function ToolGroup({
  label,
  note,
  tools,
}: {
  label: string
  note?: string
  tools: McpConnectorTool[]
}) {
  const headingId = useId()
  if (tools.length === 0) return null
  return (
    <section aria-labelledby={headingId} className="rounded-md border border-line">
      <div className="space-y-1 border-b border-border px-4 py-2.5">
        <h4 id={headingId} className="text-sm font-medium">
          {label} <span className="font-normal text-muted-foreground">({tools.length})</span>
        </h4>
        {note ? <p className="text-xs text-muted-foreground">{note}</p> : null}
      </div>
      <ul className="divide-y divide-border">
        {tools.map((tool) => (
          <ToolRow key={tool.name} tool={tool} />
        ))}
      </ul>
    </section>
  )
}

function NotAvailable({ tools }: { tools: McpUnavailableTool[] }) {
  if (tools.length === 0) return null
  return (
    <details className="rounded-md border border-line px-4 py-3 text-sm">
      <summary className="cursor-pointer text-muted-foreground">
        Not available ({tools.length})
      </summary>
      <p className="mt-2 text-xs text-muted-foreground">{NOT_AVAILABLE_SENTENCE}</p>
      <ul className="mt-2 space-y-1">
        {tools.map((tool) => (
          <li key={tool.name} className="text-xs">
            {tool.title ? `${tool.title} ` : null}
            <span className="font-mono text-muted-foreground">{tool.name}</span>
          </li>
        ))}
      </ul>
    </details>
  )
}

/** The Tools tab: for each server, what the agent can use and what it cannot. */
export function McpTools({ servers }: { servers: McpConnector[] }) {
  return (
    <div className="space-y-6">
      {servers.map((connector) => (
        <section
          key={connector.key}
          className="space-y-3"
          aria-label={servers.length > 1 ? connector.title : undefined}
        >
          {servers.length > 1 ? <h3 className="text-sm font-medium">{connector.title}</h3> : null}
          <ToolGroup
            label="The agent can use"
            tools={connector.tools.filter((tool) => tool.offered)}
          />
          <ToolGroup
            label="Not used yet"
            note={WAITING_SENTENCE}
            tools={connector.tools.filter((tool) => !tool.offered)}
          />
          {connector.tools.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              {connector.title} listed no tools yet. Test the connection to see them.
            </p>
          ) : null}
          <NotAvailable tools={connector.unavailable_tools} />
        </section>
      ))}
    </div>
  )
}
