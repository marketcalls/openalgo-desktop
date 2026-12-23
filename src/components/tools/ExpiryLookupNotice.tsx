import { RefreshCw, TriangleAlert } from 'lucide-react'
import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Spinner } from '@/components/ui/page-loader'
import type { ExpiryLookup } from '@/hooks/useExpiryLookup'
import { INSET, RULE_LINE } from '@/lib/classes'
import { cn } from '@/lib/utils'

/** A notice as a band of a flush page, on the same hairlines as the page's own bands. */
function NoticeBand({ children }: { children: ReactNode }) {
  return <div className={cn('border-b bg-surface py-3', RULE_LINE, INSET)}>{children}</div>
}

/** The page that fixes the cause, beside Retry. */
function FixLink({ to, children }: { to: string; children: ReactNode }) {
  return (
    <Button asChild variant="link" size="sm" className="max-md:h-11">
      <Link to={to}>{children}</Link>
    </Button>
  )
}

/**
 * What the option tools show while their expiry lookup is not ready: a
 * spinner only while it is actually running, otherwise a lasting sentence
 * with Retry and, where it helps, the page that fixes the cause.
 *
 * The running row lies over the top of the content under the tool's control
 * band, so a lookup that answers at once does not push the charts down and
 * back.
 *
 * Desktop: the web pages have no such state (TOOLS-02).
 */
export function ExpiryLookupNotice({ lookup }: { lookup: ExpiryLookup }) {
  if (lookup.phase === 'idle' || lookup.phase === 'ready') return null
  if (lookup.phase === 'loading') {
    return (
      <div className="relative z-20 h-0">
        <div
          role="status"
          className={cn(
            'absolute inset-x-0 top-0 flex min-h-10 items-center gap-2 border-b bg-surface text-sm text-text-2',
            RULE_LINE,
            INSET
          )}
          data-testid="expiry-lookup-loading"
        >
          <Spinner />
          Loading expiry dates...
        </div>
      </div>
    )
  }
  const title =
    lookup.phase === 'empty'
      ? 'No live expiry dates'
      : lookup.phase === 'master'
        ? 'Master contract not loaded'
        : lookup.phase === 'signin'
          ? 'Sign in again'
          : 'Expiry dates could not be loaded'
  return (
    <NoticeBand>
      <Alert variant={lookup.phase === 'empty' ? 'default' : 'warning'}>
        <TriangleAlert />
        <AlertTitle>{title}</AlertTitle>
        <AlertDescription>
          <p>{lookup.message}</p>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button variant="outline" size="sm" className="max-md:h-11" onClick={lookup.retry}>
              <RefreshCw />
              Retry
            </Button>
            {(lookup.phase === 'master' || lookup.phase === 'empty') && (
              <FixLink to="/master-contract">Open Master Contract</FixLink>
            )}
            {lookup.phase === 'signin' && <FixLink to="/login">Sign in</FixLink>}
          </div>
        </AlertDescription>
      </Alert>
    </NoticeBand>
  )
}

/** The Option Chain reads the chain with the API key; without one it cannot start. */
export function ApiKeyNotice() {
  return (
    <NoticeBand>
      <Alert variant="warning">
        <TriangleAlert />
        <AlertTitle>API key needed</AlertTitle>
        <AlertDescription>
          <p>
            The option chain is loaded with your OpenAlgo API key, and none is set up. Generate one
            on the API Key page, then come back.
          </p>
          <div className="mt-2 -ml-1">
            <FixLink to="/apikey">Open API Key</FixLink>
          </div>
        </AlertDescription>
      </Alert>
    </NoticeBand>
  )
}
