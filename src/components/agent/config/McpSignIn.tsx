import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import {
  type McpConnector,
  mcpErrorMessage,
  mcpQueryKeys,
  signOutMcpConnector,
  startMcpSignIn,
} from '@/api/agentMcp'
import { Button } from '@/components/ui/button'
import { signInNeeded } from './mcpConnectors'
import type { McpSignIn } from './useMcpSignIn'

/** A sign-in under way, or why the last one ended. */
export function McpSignInProgress({ title, signIn }: { title: string; signIn: McpSignIn }) {
  const { flow, error } = signIn
  if (!flow) {
    return error ? (
      <p role="alert" className="text-sm text-loss">
        {error}
      </p>
    ) : null
  }
  const returned = flow.state === 'returned'
  return (
    <div className="space-y-2 rounded-md border border-border bg-muted/40 p-3">
      <p role="status" className="text-sm">
        {returned
          ? `${flow.provider} signed you in. Connect ${title} with that sign-in? OpenAlgo then sends the sign-in code to ${flow.token_host} and gets the access there.`
          : `The sign-in page of ${flow.provider} opened in your browser. Sign in and allow OpenAlgo there, then come back here.`}
      </p>
      {flow.authorization_url ? (
        <p className="text-xs text-muted-foreground">
          If no page opened,{' '}
          <a
            href={flow.authorization_url}
            target="_blank"
            rel="noopener noreferrer"
            className="font-medium underline underline-offset-4"
          >
            open the sign-in page
          </a>
          .
        </p>
      ) : null}
      <div className="flex gap-2">
        {returned ? (
          <Button type="button" size="sm" disabled={signIn.connecting} onClick={signIn.connect}>
            {signIn.connecting ? 'Connecting' : 'Connect'}
          </Button>
        ) : null}
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={signIn.connecting}
          onClick={signIn.cancel}
        >
          Cancel
        </Button>
      </div>
    </div>
  )
}

/** Sign in, or reconnect one whose sign-in ended. */
export function McpSignInButton({
  connector,
  signIn,
}: {
  connector: McpConnector
  signIn: McpSignIn
}) {
  const again = connector.auth_method === 'auto' || signInNeeded(connector) !== 'needs_sign_in'
  return (
    <Button
      type="button"
      size="sm"
      disabled={signIn.busy}
      onClick={() => signIn.start(() => startMcpSignIn(connector.key))}
    >
      {signIn.starting ? 'Starting' : again ? 'Reconnect' : 'Sign in'}
    </Button>
  )
}

/** Where the sign-in of a connector is, with what can be done about it. */
export function McpSignInControls({
  connector,
  signIn,
}: {
  connector: McpConnector
  signIn: McpSignIn
}) {
  const queryClient = useQueryClient()
  const [error, setError] = useState<string | null>(null)
  const signOut = useMutation({
    mutationFn: () => signOutMcpConnector(connector.key),
    onMutate: () => setError(null),
    onError: (cause) =>
      setError(
        mcpErrorMessage(cause, `OpenAlgo could not sign out of ${connector.title}. Try again.`)
      ),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })
    },
  })
  const signedIn = signInNeeded(connector) === null
  return (
    <div className="space-y-2">
      <div className="flex gap-2">
        <McpSignInButton connector={connector} signIn={signIn} />
        {signedIn && connector.auth_method === 'oauth' ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={signIn.busy || signOut.isPending}
            onClick={() => signOut.mutate()}
          >
            {signOut.isPending ? 'Signing out' : 'Sign out'}
          </Button>
        ) : null}
      </div>
      {error ? (
        <p role="alert" className="text-sm text-loss">
          {error}
        </p>
      ) : null}
    </div>
  )
}
