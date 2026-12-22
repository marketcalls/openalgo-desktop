/**
 * Desktop-only: which build of OpenAlgo serves this page.
 *
 * The desktop app and the OpenAlgo server (the same app for a Linux server,
 * reached through nginx on the trader's domain) share every page. A few
 * things only the desktop does: the ngrok tunnel, the access-from-other-
 * devices switch, creating the account in the browser. The server answers
 * `edition: "server"` in `/auth/app-info` (docs/server-build.md, W7).
 */

import { useSyncExternalStore } from 'react'
import { readJsonReply } from '@/lib/jsonReply'

export type Edition = 'desktop' | 'server'

/** How long after an ask that got no answer the next one follows, while a
 * page waits for it. */
export const EDITION_RETRY_MS = 3_000

let known: Edition | null = null
let asking = false
let retry: ReturnType<typeof setTimeout> | null = null
const listeners = new Set<() => void>()

/** One ask. Null when no readable answer came: that says nothing about the
 * build, and taken for the desktop it made a server's pages the desktop's
 * until a reload. */
async function ask(): Promise<Edition | null> {
  try {
    const reply = await fetch('/auth/app-info')
    const d = await readJsonReply<{ status?: unknown; edition?: unknown }>(reply)
    if (d?.status !== 'success') return null
    return d.edition === 'server' ? 'server' : 'desktop'
  } catch {
    return null
  }
}

function stopRetrying(): void {
  if (retry !== null) clearTimeout(retry)
  retry = null
}

/** Ask, and ask again while a page waits, until there is an answer. */
async function learn(): Promise<void> {
  stopRetrying()
  if (known !== null || asking) return
  asking = true
  const answer = await ask()
  asking = false
  if (answer === null) {
    if (listeners.size > 0) retry = setTimeout(learn, EDITION_RETRY_MS)
    return
  }
  known = answer
  for (const l of listeners) l()
}

/** For tests: forget the answer. */
export function resetEditionForTests(): void {
  stopRetrying()
  known = null
  asking = false
}

function subscribe(onChange: () => void): () => void {
  listeners.add(onChange)
  void learn()
  return () => {
    listeners.delete(onChange)
    if (listeners.size === 0) stopRetrying()
  }
}

/** The edition, asked once per page load, or null until it is known. */
export function useEdition(): Edition | null {
  return useSyncExternalStore(
    subscribe,
    () => known,
    () => null
  )
}
