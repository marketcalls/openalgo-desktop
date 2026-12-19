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

let pending: Promise<Edition> | null = null
let known: Edition | null = null
const listeners = new Set<() => void>()

/** The edition, asked once per page load. A failed ask is asked again next time. */
export function loadEdition(): Promise<Edition> {
  if (!pending) {
    pending = fetch('/auth/app-info')
      .then((r) => readJsonReply<{ status?: unknown; edition?: unknown }>(r))
      .then(
        (d): Edition => (d?.status === 'success' && d.edition === 'server' ? 'server' : 'desktop')
      )
      .catch((): Edition => {
        pending = null
        return 'desktop'
      })
  }
  return pending
}

/** For tests: forget the answer. */
export function resetEditionForTests(): void {
  pending = null
  known = null
}

function subscribe(onChange: () => void): () => void {
  listeners.add(onChange)
  if (known === null) {
    loadEdition().then((e) => {
      known = e
      for (const l of listeners) l()
    })
  }
  return () => {
    listeners.delete(onChange)
  }
}

/** The edition, or null until it is known. */
export function useEdition(): Edition | null {
  return useSyncExternalStore(
    subscribe,
    () => known,
    () => null
  )
}
