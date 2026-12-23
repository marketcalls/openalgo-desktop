/**
 * Desktop-only: the Profile's server addresses on the OpenAlgo server.
 *
 * On the desktop the Server Configuration card edits the tunnel and the
 * public addresses. On the server nginx serves the app on the trader's
 * domain and the installer set the addresses, so they are shown here
 * read-only (docs/server-build.md, W7).
 */

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

interface ServerAddressesCardProps {
  hostServer: string
  websocketUrl: string
}

export function ServerAddressesCard({ hostServer, websocketUrl }: ServerAddressesCardProps) {
  return (
    <Card className="border-0 border-b">
      <CardHeader>
        <CardTitle>Server Configuration</CardTitle>
      </CardHeader>
      <CardContent className="space-y-4">
        <CardDescription>
          TradingView, Chartink, GoCharting and your other platforms reach this OpenAlgo server on
          your domain over https. Change the domain with change-domain.sh on the server.
        </CardDescription>
        <div className="grid gap-4 md:grid-cols-2">
          <div className="min-w-0 space-y-2">
            <Label htmlFor="server-host-server">Host Server URL</Label>
            <Input
              id="server-host-server"
              className="h-11 font-mono md:h-9"
              value={hostServer}
              readOnly
            />
          </div>
          <div className="min-w-0 space-y-2">
            <Label htmlFor="server-websocket-url">WebSocket URL</Label>
            <Input
              id="server-websocket-url"
              className="h-11 font-mono md:h-9"
              value={websocketUrl}
              readOnly
            />
          </div>
        </div>
      </CardContent>
    </Card>
  )
}
