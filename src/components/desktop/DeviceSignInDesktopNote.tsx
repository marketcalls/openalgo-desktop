import { useQuery } from '@tanstack/react-query'
import { Info } from 'lucide-react'
import { Link } from 'react-router'
import { serverSettingsApi } from '@/api/server-settings'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { useEdition } from '@/lib/edition'

/** On the desktop: whether a device can reach this computer, the tunnel, and the lock. */
function DesktopNote() {
  const server = useQuery({
    queryKey: ['server-settings'],
    queryFn: () => serverSettingsApi.get(),
    retry: false,
  })
  const lanOff = server.data?.lan_enabled === false

  return (
    <div className="space-y-2">
      {lanOff && (
        <p>
          A phone or TV on your network cannot reach OpenAlgo Desktop yet. Turn on{' '}
          <strong>Allow access from other devices</strong> in{' '}
          <Link to="/settings/server" className="font-medium underline">
            Server Settings
          </Link>
          , then sign the device in with this computer's network address.
        </p>
      )}
      <p>
        Through OpenAlgo Desktop's built-in ngrok address a device can sign in and use the API, but
        not the live feed.
      </p>
      <p>
        Devices work only while OpenAlgo Desktop is open and you are signed in to it. After it
        starts and after you log out, they wait until you sign in again; none is signed out.
      </p>
    </div>
  )
}

/** On a server: its own address is the way in, and the lock is the same. */
function ServerNote() {
  return (
    <div className="space-y-2">
      <p>
        A phone or TV signs in with this server's address,{' '}
        <strong className="break-all">{window.location.origin}</strong>, from any network.
      </p>
      <p>
        Devices work only while you are signed in to OpenAlgo on this server. After it starts and
        after you log out, they wait until you sign in again; none is signed out.
      </p>
    </div>
  )
}

/**
 * Desktop departure from the web's Admin, Device sign-in page. The web runs
 * on a server a phone can already reach; OpenAlgo Desktop listens on this
 * computer only until "Allow access from other devices" is on in Server
 * Settings, so the note says whether a device on the network can reach it.
 * It also says what the desktop does differently: through the built-in ngrok
 * address a device signs in and uses the API but gets no live feed, and while
 * OpenAlgo Desktop is locked (from its start until the trader signs in, and
 * after a logout) devices stop working without being signed out (KEY-01).
 * An OpenAlgo server has no such switch and no tunnel: devices reach it at
 * its domain, and only the lock is the same.
 */
export function DeviceSignInDesktopNote() {
  const edition = useEdition()
  if (edition === null) return null
  return (
    <Alert data-testid="device-sign-in-desktop-note" className="max-w-3xl">
      <Info className="h-4 w-4" aria-hidden="true" />
      <AlertDescription>{edition === 'server' ? <ServerNote /> : <DesktopNote />}</AlertDescription>
    </Alert>
  )
}
