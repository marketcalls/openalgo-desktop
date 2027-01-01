// Desktop-only: a change to what a bot keeps for good, as its approval card
// shows it. The server asks for one in a chat that has read a web page, a file
// or a connector's answer (the web saves without asking), and draws the card
// from the change itself, never from the model's words for it.

export interface KeepChange {
  headline: string
  /** The entries or the skill that go, as they stand, and how many more there are. */
  goes: string | null
  more: number
  /** What is stored, as it is stored, and the last day it holds. */
  keeps: string | null
  until: string | null
  /** What `keeps` and `goes` are: "note" or "skill". */
  what: 'note' | 'skill'
}

type Args = Record<string, unknown>

function text(value: unknown): string | null {
  return typeof value === 'string' && value !== '' ? value : null
}

/** The Agent's tools that change what a bot keeps across its chats. */
const KEEP_TOOLS: Readonly<Record<string, (args: Args) => KeepChange | null>> = {
  memory_update: memoryChange,
  skill_manage: skillChange,
}

export function isKeepTool(tool: string): boolean {
  return Object.hasOwn(KEEP_TOOLS, tool)
}

/** The change on a card; null when the card does not say what it is. */
export function keepChange(tool: string, args: Args): KeepChange | null {
  return isKeepTool(tool) ? KEEP_TOOLS[tool](args) : null
}

function memoryChange(args: Args): KeepChange | null {
  const keeps = text(args.keeps)
  const forgets = text(args.forgets)
  const goes = Array.isArray(args.goes)
    ? args.goes.filter((entry): entry is string => typeof entry === 'string')
    : []
  if (keeps === null && forgets === null && goes.length === 0) return null
  return {
    headline: memoryHeadline(keeps, forgets, goes.length),
    goes: text(goes.join('\n')),
    more: typeof args.more === 'number' ? args.more : 0,
    keeps,
    until: text(args.until),
    what: 'note',
  }
}

function memoryHeadline(keeps: string | null, forgets: string | null, goes: number): string {
  if (forgets !== null) return `Forget "${forgets}", in its memory and in searches of past chats`
  if (keeps === null) return 'Remove an entry from its memory'
  return goes > 0 ? 'Replace an entry in its memory' : 'Save to its memory'
}

/** A skill's whole text: when it is used, then its rules. */
function skillText(value: unknown): string | null {
  const { description, body } = (value ?? {}) as Args
  const parts = [text(description), text(body)]
  return parts.includes(null) ? null : parts.join('\n\n')
}

function skillChange(args: Args): KeepChange | null {
  const name = text(args.name)
  const goes = skillText(args.before)
  const keeps = skillText(args.after)
  const unread = (args.before && !goes) || (args.after && !keeps)
  if (name === null || unread || (goes === null && keeps === null)) return null
  return {
    headline: skillHeadline(name, goes, keeps),
    goes,
    more: 0,
    keeps,
    until: null,
    what: 'skill',
  }
}

function skillHeadline(name: string, goes: string | null, keeps: string | null): string {
  if (keeps === null) return `Delete its skill ${name}`
  return goes === null ? `Teach it the skill ${name}` : `Change its skill ${name}`
}
