import { useState } from 'react'
import { Link } from 'react-router'
import { connectorPagePath, MCP_KEY_PATTERN, startMcpSignIn } from '@/api/agentMcp'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import { McpSignInProgress } from '../config/McpSignIn'
import { useMcpSignIn } from '../config/useMcpSignIn'

/** The `Viz` kind of the card a turn shows when a connector needs the trader to sign in. */
export const CONNECTOR_SIGN_IN_VIZ = 'connector_sign_in'

/**
 * A connector the agent tried to use has no working sign-in. The card says
 * so in plain text and signs in to it here; it sends nothing to the agent.
 * It leads only to the page of the connector it names.
 */
export function ConnectorSignInCard({
  spec,
  className,
}: {
  spec: Record<string, unknown>
  className?: string
}) {
  const key = typeof spec.key === 'string' && MCP_KEY_PATTERN.test(spec.key) ? spec.key : null
  const title = typeof spec.title === 'string' && spec.title ? spec.title : 'This connector'
  const expired = spec.state === 'expired'
  const [connected, setConnected] = useState(false)
  const signIn = useMcpSignIn(title, () => setConnected(true))
  if (!key) return null
  const page = connectorPagePath({ source: 'custom', key, module_slug: null })
  return (
    <div
      className={cn(
        'space-y-3 rounded-lg border border-amber-500/40 bg-amber-500/5 px-4 py-3',
        className
      )}
    >
      {connected ? (
        <p role="status" className="text-sm">
          {title} is connected. Ask again.
        </p>
      ) : (
        <>
          <p className="text-sm">
            {expired
              ? `OpenAlgo lost access to ${title}: its sign-in stopped working. Reconnect, then ask again.`
              : `${title} needs you to sign in before the agent can use it. Sign in, then ask again.`}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="sm"
              disabled={signIn.busy}
              onClick={() => signIn.start(() => startMcpSignIn(key))}
            >
              {expired ? 'Reconnect' : 'Sign in'}
            </Button>
            <Link to={page} className="text-xs underline underline-offset-4">
              Open the connector's page
            </Link>
          </div>
          <McpSignInProgress title={title} signIn={signIn} />
        </>
      )}
    </div>
  )
}
