import { useEffect, useState } from 'react'
import { CentredSignInFrame } from '@/components/sign-in/SignInFrame'
import { LEAD, PANEL_TITLE, RULE } from '@/components/sign-in/signInStyles'
import { Spinner } from '@/components/ui/page-loader'
import { useEdition } from '@/lib/edition'
import { readJsonReply } from '@/lib/jsonReply'
import { cn } from '@/lib/utils'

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
      <CentredSignInFrame>
        <Spinner size={32} className="text-text-2" />
        <output className="sr-only">Loading</output>
      </CentredSignInFrame>
    )
  }
  return <SetupLinkMissing />
}

/** What a server page that asks for its setup link shows when opened without it. */
function SetupLinkMissing() {
  return (
    <CentredSignInFrame>
      <section
        aria-labelledby="setup-link-heading"
        className={cn(
          'flex w-full max-w-lg flex-col gap-4 border border-line bg-surface px-4 py-6 md:px-8 md:py-8',
          RULE
        )}
      >
        <h1 id="setup-link-heading" className={PANEL_TITLE}>
          Open your setup link
        </h1>
        <p className={LEAD}>
          This OpenAlgo server creates its account only with its one-time setup link, which the
          installer or openalgo-ctl printed. Open that link in this browser to create your account.
        </p>
        <p className="text-sm leading-5 text-text-2">
          If you no longer have it, connect to the server over SSH and run this for a new one (add
          the instance's name if the server runs more than one):
        </p>
        <pre className="overflow-x-auto rounded-md border border-line bg-raised p-3 font-mono text-sm leading-5">
          sudo openalgo-ctl setup-link
        </pre>
      </section>
    </CentredSignInFrame>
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
