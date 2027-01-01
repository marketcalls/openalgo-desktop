/**
 * Desktop: a saved header value stays with the server it was given for. The
 * server refuses an edit that keeps one for an address on another server
 * (`src-tauri/src/agent/mcp/store.rs`, `keep_to_their_server`); the form says
 * so before it is sent. The web keeps the value.
 */

import type { HeaderDraft } from './mcpHeaders'

/** Whether two addresses are of one server: the same scheme, host and port. */
export function sameServer(a: string, b: string): boolean {
  try {
    return new URL(a.trim()).origin === new URL(b.trim()).origin
  } catch {
    return false
  }
}

/** Why headers saved for `from` cannot be saved for `to`, or null. */
export function movedKeyProblem(rows: HeaderDraft[], from: string, to: string): string | null {
  const kept = rows.filter((row) => row.saved && !row.value.trim()).map((row) => row.name.trim())
  if (kept.length === 0 || sameServer(from, to)) return null
  return `The new address is on a different server. Enter the value of ${kept.join(' and ')} again for it, or remove it: OpenAlgo does not send a saved key to another server.`
}
