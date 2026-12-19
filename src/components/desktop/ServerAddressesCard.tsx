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
    <Card>
      <CardHeader>
        <CardTitle>Server Configuration</CardTitle>
        <CardDescription>
          TradingView, Chartink, GoCharting and your other platforms reach this OpenAlgo server on
          your domain over https. Change the domain with change-domain.sh on the server.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="space-y-2">
          <Label htmlFor="server-host-server">Host Server URL</Label>
          <Input id="server-host-server" value={hostServer} readOnly />
        </div>
        <div className="space-y-2">
          <Label htmlFor="server-websocket-url">WebSocket URL</Label>
          <Input id="server-websocket-url" value={websocketUrl} readOnly />
        </div>
      </CardContent>
    </Card>
  )
}
