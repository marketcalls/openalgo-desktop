/** The Agent's tools that save what the trader reads whole on the card before approving it. */
export const SAVE_TOOLS: ReadonlySet<string> = new Set(['save_openscript', 'save_flow'])

export function isSaveTool(tool: string): boolean {
  return SAVE_TOOLS.has(tool)
}

/** The argument a save's text arrives in. */
export function savedField(tool: string): 'workflow' | 'source' {
  return tool === 'save_flow' ? 'workflow' : 'source'
}

/**
 * Whether a save's card shows all of what it writes: its text arrived and the
 * server named nothing it could not show. A card stored by an earlier version
 * names nothing at all (it cut the text at 2,000 characters), so it does not.
 */
export function shownWhole(
  tool: string,
  args: Record<string, unknown>,
  missing: readonly string[]
): boolean {
  return (
    typeof args[savedField(tool)] === 'string' &&
    Array.isArray(args.hidden) &&
    args.hidden.length === 0 &&
    missing.length === 0
  )
}
