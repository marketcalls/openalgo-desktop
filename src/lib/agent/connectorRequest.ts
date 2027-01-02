// One request to a connector's tool, as its approval card shows it. The
// server draws the card from what it will send; nothing here is worked out
// from the model's words or looked up.

export interface ConnectorRequest {
  /** The connector's name as the trader sees it, and its key. */
  title: string
  server: string
  tool: string
  /** What is sent, as one text, whole. */
  sends: string
  /** How many characters that is, as the server counts them; null when it did not say. */
  characters: number | null
  /** Whether the service says that the tool deletes or overwrites. */
  deletes: boolean
}

/** The agent's tools whose card is a request to a connector: one that always asks, and a call too long to send unasked. */
const REQUESTS = new Set(['request_mcp_action', 'call_mcp_tool'])

export function isConnectorRequest(tool: string): boolean {
  return REQUESTS.has(tool)
}

function text(value: unknown): string | null {
  return typeof value === 'string' && value !== '' ? value : null
}

/** The request on a card; null when the card does not say all of it. */
export function connectorRequest(args: Record<string, unknown>): ConnectorRequest | null {
  const server = text(args.server)
  const title = text(args.title)
  const tool = text(args.tool)
  const sends = text(args.arguments)
  if (server === null || title === null || tool === null || sends === null) return null
  const characters = typeof args.characters === 'number' ? args.characters : null
  return { server, title, tool, sends, characters, deletes: args.deletes === true }
}
