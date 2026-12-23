import { RefreshCw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { type ServerComponent, serverSettingsApi } from '@/api/server-settings'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { RULE } from '@/lib/classes'
import { cn } from '@/lib/utils'

/**
 * Desktop departure from the web's Profile page (docs-35). The web's Server
 * Status card lists its Flask app, WebSocket proxy and ZeroMQ bus with their
 * configured ports, each always "Running". The desktop has no Flask or
 * ZeroMQ, so this card shows the parts the desktop runs, each with the state
 * the server reports (services/system_info/components.rs): its listeners,
 * the broker's streams, the order checks and the health checks. A part that
 * is down says why and what to do.
 *
 * Read when the card opens and on Refresh; the time it was read is shown, so
 * the card never claims more than it knows.
 */

const BADGE = {
  ok: 'status-done',
  waiting: 'status-warning',
  problem: 'status-failed',
  off: 'status-off',
} as const satisfies Record<ServerComponent['state'], string>

export function ServerStatusCard() {
  const [parts, setParts] = useState<ServerComponent[] | null>(null)
  const [checkedAt, setCheckedAt] = useState<Date | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)

  const load = useCallback(async () => {
    setLoading(true)
    try {
      const settings = await serverSettingsApi.get()
      setParts(settings.components ?? [])
      setCheckedAt(new Date())
      setError(null)
    } catch {
      setError('The server status could not be read. Choose Refresh to try again.')
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void load()
  }, [load])

  return (
    <Card className="border-0 border-b">
      <CardHeader className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <CardTitle className="flex-1">Server Status</CardTitle>
        <Button
          variant="outline"
          size="sm"
          className="h-11 w-full md:h-7 md:w-auto"
          onClick={() => void load()}
          disabled={loading}
        >
          <RefreshCw className={cn('h-4 w-4', loading && 'animate-spin')} />
          Refresh
        </Button>
      </CardHeader>
      <CardContent className="p-0">
        <CardDescription className="p-(--card-pad)">
          The parts of OpenAlgo Desktop that are running, and how each one is doing
          {checkedAt ? `, as of ${checkedAt.toLocaleTimeString()}` : ''}.
        </CardDescription>
        {error ? (
          <p role="alert" className="px-(--card-pad) pb-(--card-pad) text-sm text-loss">
            {error}
          </p>
        ) : parts === null ? (
          <p className="px-(--card-pad) pb-(--card-pad) text-sm text-text-2">Checking...</p>
        ) : (
          <ul className="grid md:grid-cols-2 lg:grid-cols-3">
            {parts.map((p) => (
              <li
                key={p.name}
                aria-label={`${p.name}: ${p.label}`}
                className={cn(
                  'flex min-w-0 flex-col gap-1 border-t border-line px-(--card-pad) py-3',
                  RULE
                )}
              >
                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm font-medium">{p.name}</span>
                  <Badge variant={BADGE[p.state]} className="bg-raised px-2">
                    {p.label}
                  </Badge>
                </div>
                {p.address ? (
                  <span className="font-mono text-xs text-text-2">{p.address}</span>
                ) : null}
                {p.detail ? <span className="text-xs text-text-2">{p.detail}</span> : null}
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  )
}
