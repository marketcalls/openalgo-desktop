import { connectorRequest } from '@/lib/agent/connectorRequest'
import { WholeText } from './SaveRequest'

interface ConnectorRequestCardProps {
  args: Record<string, unknown>
  /** Why it is asked, in the server's words. */
  reason?: string
}

/**
 * One request to a connector, waiting for the trader: the connector, its
 * tool and the exact text that is sent (the web's `McpActionRequest`).
 */
export function ConnectorRequestCard({ args, reason }: ConnectorRequestCardProps) {
  const request = connectorRequest(args)
  return (
    <li className="rounded-md border border-amber-500/40 bg-background/60 p-2 dark:border-amber-600/40">
      <p className="text-xs font-medium text-foreground">
        Send a request to {request?.title ?? 'a connector'}
      </p>
      {reason ? <p className="mt-1 text-xs text-muted-foreground">{reason}</p> : null}
      {request === null ? (
        <p className="mt-1 text-xs text-amber-900 dark:text-amber-200">
          What would be sent did not arrive, so it cannot be approved. Reject it and ask again.
        </p>
      ) : (
        <>
          {request.deletes ? (
            <p className="mt-1 text-xs text-amber-900 dark:text-amber-200">
              This tool can delete or overwrite what the service holds.
            </p>
          ) : null}
          <dl className="mt-1 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 gap-y-0.5 text-xs">
            <dt className="text-muted-foreground">Connector</dt>
            <dd className="break-all">
              {request.title}{' '}
              <span className="font-mono text-muted-foreground">({request.server})</span>
            </dd>
            <dt className="text-muted-foreground">Tool</dt>
            <dd className="break-all font-mono">{request.tool}</dd>
            {request.characters === null ? null : (
              <>
                <dt className="text-muted-foreground">Sends</dt>
                <dd>{request.characters.toLocaleString('en-IN')} characters</dd>
              </>
            )}
          </dl>
          <WholeText value={request.sends} what="request" />
        </>
      )}
    </li>
  )
}
