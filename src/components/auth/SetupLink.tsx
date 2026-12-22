import { Loader2 } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Card, CardContent } from '@/components/ui/card'
import { useEdition } from '@/lib/edition'
import { readJsonReply } from '@/lib/jsonReply'

/**
 * Desktop-only, for the OpenAlgo server (docs/server-build.md W6). As on the
 * web, while no account exists the setup page shows the form to whoever
 * opens it. An instance can ask for a one-time setup link instead
 * (`https://<domain>/setup#<token>`, installed with `--setup-link` or after
 * `sudo openalgo-ctl setup-link`), and says so in `/auth/check-setup`
 * (`needs_setup_link`); then the form needs the link.
 *
 * The token rides in the URL fragment, which no browser sends to a server,
 * so it reaches no log and no Referer. The page reads it once, takes it
 * out of the address bar and history at once, and sends it in the setup
 * form's body. The desktop needs no link and asks nothing.
 */

/** The fragment's token, read once per page load. */
function readToken(): string | null {
  const token = window.location.hash.replace(/^#/, '').trim()
  return /^[A-Za-z0-9_-]{43,128}$/.test(token) ? token : null
}

/** Whether this server instance asks for its setup link; false when that cannot be read (the server still refuses the form). */
async function linkNeeded(): Promise<boolean> {
  try {
    const d = await readJsonReply<{ needs_setup_link?: unknown }>(await fetch('/auth/check-setup'))
    return d?.needs_setup_link === true
  } catch {
    return false
  }
}

export interface SetupLink {
  /**
   * What the server's page shows instead of the form: `checking` while it
   * asks whether the instance needs its link, `missing` when it does and
   * the page was opened without it. Never on the desktop.
   */
  blocked: 'checking' | 'missing' | null
  /** The token to send with the account; never on the desktop. */
  token: string | null
}

export function useSetupLink(): SetupLink {
  const edition = useEdition()
  const [token] = useState(readToken)
  const [needed, setNeeded] = useState<boolean | null>(null)
  useEffect(() => {
    if (window.location.hash) {
      window.history.replaceState(
        window.history.state,
        '',
        window.location.pathname + window.location.search
      )
    }
  }, [])
  const server = edition === 'server'
  const asks = server && token === null
  // react-doctor-disable-next-line react-doctor/no-fetch-in-effect -- asked once per page load (asks only turns true once the edition is known), and the live flag drops a reply after unmount
  useEffect(() => {
    if (!asks) return
    let live = true
    linkNeeded().then((n) => {
      if (live) setNeeded(n)
    })
    return () => {
      live = false
    }
  }, [asks])
  let blocked: SetupLink['blocked'] = null
  if (asks) blocked = needed === null ? 'checking' : needed ? 'missing' : null
  // Not only once the server is known to be one: the fragment is gone from
  // the address bar, so a token held back here would be lost.
  return { blocked, token: edition === 'desktop' ? null : token }
}

/** What a server page shows instead of the form while `blocked`. */
export function SetupLinkBlocked({ state }: { state: 'checking' | 'missing' }) {
  if (state === 'checking') {
    return (
      <div className="min-h-screen bg-background flex items-center justify-center">
        <Loader2 className="h-8 w-8 animate-spin text-muted-foreground" aria-label="Loading" />
      </div>
    )
  }
  return <SetupLinkMissing />
}

/** What a server page that asks for its setup link shows when opened without it. */
function SetupLinkMissing() {
  return (
    <div className="min-h-screen bg-background flex items-center justify-center py-12 px-4">
      <Card className="w-full max-w-lg">
        <CardContent className="p-6 space-y-4">
          <h1 className="text-2xl font-bold">Open your setup link</h1>
          <p className="text-muted-foreground">
            This OpenAlgo server creates its account only with its one-time setup link, which the
            installer or openalgo-ctl printed. Open that link in this browser to create your
            account.
          </p>
          <p className="text-muted-foreground">
            If you no longer have it, connect to the server over SSH and run this for a new one (add
            the instance's name if the server runs more than one):
          </p>
          <pre className="rounded bg-muted p-3 font-mono text-sm overflow-x-auto">
            sudo openalgo-ctl setup-link
          </pre>
        </CardContent>
      </Card>
    </div>
  )
}

/** The refusal the server gave the setup form, or null for one to word here. */
export function setupRefusal(body: string): string | null {
  try {
    const message = (JSON.parse(body) as { message?: unknown }).message
    return typeof message === 'string' && message !== '' ? message : null
  } catch {
    return null
  }
}
