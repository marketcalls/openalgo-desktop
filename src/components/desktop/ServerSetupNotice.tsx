/**
 * Desktop-only: the setup page on the OpenAlgo server.
 *
 * A fresh server on the internet must not be claimed by whoever opens it
 * first, so its account is created on the server's command line, never in
 * a browser (docs/server-build.md, W6). The server refuses a browser setup
 * with the same sentence.
 */

import { Info } from 'lucide-react'
import { Link } from 'react-router'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'

export function ServerSetupNotice() {
  return (
    <div className="min-h-screen bg-background flex items-center justify-center py-12 px-4">
      <div className="container max-w-xl space-y-6">
        <Alert>
          <Info className="h-5 w-5" />
          <AlertTitle>Create the account on the server</AlertTitle>
          <AlertDescription>
            The OpenAlgo account is created on the server itself, not in a browser, so nobody else
            can claim a new server. On the server, run: openalgo-server setup (the installer does
            this as its last step). Then sign in here.
          </AlertDescription>
        </Alert>
        <Button asChild>
          <Link to="/login">Go to sign in</Link>
        </Button>
      </div>
    </div>
  )
}
