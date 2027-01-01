// Desktop-only: a change to what a bot keeps for good, as its approval card
// shows it. The server asks for one in a chat that has read a web page, a file
// or a connector's answer (the web saves without asking), and draws the card
// from the change itself, never from the model's words for it.

/** The Agent's tools that change what a bot keeps across its chats. */
const KEEP_TOOLS: ReadonlySet<string> = new Set(['memory_update'])

export function isKeepTool(tool: string): boolean {
  return KEEP_TOOLS.has(tool)
}

export interface KeepChange {
  headline: string
  /** What is stored, as it is stored, and the last day it holds. */
  keeps: string | null
  until: string | null
  /** The entries struck out or removed, as they stand, and how many more there are. */
  goes: string[]
  more: number
}

function text(value: unknown): string | null {
  return typeof value === 'string' && value !== '' ? value : null
}

/** The change on a card; null when the card does not say what it is. */
export function keepChange(args: Record<string, unknown>): KeepChange | null {
  const keeps = text(args.keeps)
  const forgets = text(args.forgets)
  const goes = Array.isArray(args.goes)
    ? args.goes.filter((entry): entry is string => typeof entry === 'string')
    : []
  if (keeps === null && forgets === null && goes.length === 0) return null
  return {
    headline: headline(keeps, forgets, goes.length),
    keeps,
    until: text(args.until),
    goes,
    more: typeof args.more === 'number' ? args.more : 0,
  }
}

function headline(keeps: string | null, forgets: string | null, goes: number): string {
  if (forgets !== null) return `Forget "${forgets}", in its memory and in searches of past chats`
  if (keeps === null) return 'Remove an entry from its memory'
  return goes > 0 ? 'Replace an entry in its memory' : 'Save to its memory'
}
