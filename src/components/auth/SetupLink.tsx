import { useEffect, useState } from 'react'
import { Card, CardContent } from '@/components/ui/card'
import { useEdition } from '@/lib/edition'

/**
 * Desktop-only, for the OpenAlgo server: the account is created in the
 * browser with the one-time setup link the installer printed
 * (`https://<domain>/setup#<token>`, docs/server-build.md W6), so the
 * first visitor of a fresh site cannot claim it.
 *
 * The token rides in the URL fragment, which no browser sends to a server,
 * so it reaches no log and no Referer. The page reads it once, takes it
 * out of the address bar and history at once, and sends it in the setup
 * form's body. The desktop needs no link.
 */

/** The fragment's token, read once per page load. */
function readToken(): string | null {
  const token = window.location.hash.replace(/^#/, '').trim()
  return /^[A-Za-z0-9_-]{43,128}$/.test(token) ? token : null
}

export interface SetupLink {
  /** True on the server until a link's token is known; never on the desktop. */
  missing: boolean
  /** The token to send with the account, on the server. */
  token: string | null
}

export function useSetupLink(): SetupLink {
  const edition = useEdition()
  const [token] = useState(readToken)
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
  return { missing: server && token === null, token: server ? token : null }
}

/** What a server page opened without its setup link shows instead of the form. */
export function SetupLinkMissing() {
  return (
    <div className="min-h-screen bg-background flex items-center justify-center py-12 px-4">
      <Card className="w-full max-w-lg">
        <CardContent className="p-6 space-y-4">
          <h1 className="text-2xl font-bold">Open your setup link</h1>
          <p className="text-muted-foreground">
            On the OpenAlgo server the account is created with the one-time setup link the installer
            printed at the end. Open that link in this browser to create your account.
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
