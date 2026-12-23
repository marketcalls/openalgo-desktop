/**
 * Desktop-only: Server Settings.
 *
 * Where OpenAlgo web takes its listen addresses from .env (FLASK_HOST_IP,
 * FLASK_PORT, WEBSOCKET_HOST, WEBSOCKET_PORT), the desktop app keeps them in
 * its own settings and changes them here. Shaped like the web's settings pages
 * (Leverage, the admin pages): one panel edge to edge, a row per setting with
 * its label on the left and its control on the right, Save and Retry.
 */

import { AlertTriangle, RefreshCw, Save, Server } from 'lucide-react'
import { type ReactNode, useCallback, useEffect, useState } from 'react'
import {
  type MarketDataStatus,
  type ServerSettings as Settings,
  serverSettingsApi,
} from '@/api/server-settings'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Spinner } from '@/components/ui/page-loader'
import { Skeleton } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import { cn } from '@/lib/utils'
import { showToast } from '@/utils/toast'

const LOOPBACK = '127.0.0.1'
const ALL_INTERFACES = '0.0.0.0'

interface FormState {
  http_host: string
  http_port: string
  ws_host: string
  ws_port: string
  lan_enabled: boolean
}

type AddressField = 'http_host' | 'http_port' | 'ws_host' | 'ws_port'

const ADDRESS_FIELDS: Record<AddressField, { id: string; label: string; port: boolean }> = {
  http_host: { id: 'http-host', label: 'App address', port: false },
  http_port: { id: 'http-port', label: 'App port', port: true },
  ws_host: { id: 'ws-host', label: 'Market data address', port: false },
  ws_port: { id: 'ws-port', label: 'Market data port', port: true },
}

/** 36 high on desktop and tablet, 44 on a phone. */
const CONTROL = 'h-11 px-[15px] md:h-9'

/** A setting's row: the label over the control on a phone, beside it from 768. */
const ROW =
  'grid gap-x-6 gap-y-1.5 border-b border-grid px-(--card-pad) py-3 md:grid-cols-[280px_minmax(0,1fr)] md:items-center xl:grid-cols-[320px_minmax(0,1fr)]'

const MESSAGE_ROW = 'border-b border-grid px-(--card-pad) py-3'

function SettingRow({ id, label, children }: { id: string; label: string; children: ReactNode }) {
  return (
    <div className={ROW}>
      <Label htmlFor={id}>{label}</Label>
      {children}
    </div>
  )
}

function toForm(settings: Settings): FormState {
  return {
    http_host: settings.http_host,
    http_port: String(settings.http_port),
    ws_host: settings.ws_host,
    ws_port: String(settings.ws_port),
    lan_enabled: settings.lan_enabled,
  }
}

function parsePort(value: string): number | null {
  if (!/^\d+$/.test(value.trim())) return null
  const port = Number(value)
  return port >= 1024 && port <= 65535 ? port : null
}

/** A sentence for the trader, or null when the form can be saved. */
export function validateServerSettings(form: FormState): string | null {
  const httpPort = parsePort(form.http_port)
  const wsPort = parsePort(form.ws_port)
  if (httpPort === null) return 'Enter an app port between 1024 and 65535.'
  if (wsPort === null) return 'Enter a market data port between 1024 and 65535.'
  if (httpPort === wsPort) return 'The app port and the market data port must be different.'
  if (!form.http_host.trim() || !form.ws_host.trim()) {
    return 'Enter an address for both the app and the market data feed.'
  }
  return null
}

/**
 * The feed could not start and the server says why. A taken port counts only
 * while it is still the saved market data port: after the trader saves
 * another one, the feed moves to it by itself.
 */
export function feedProblem(status: MarketDataStatus | undefined, wsPort?: string): boolean {
  if (!status?.message) return false
  if (status.state === 'failed') return true
  return status.state === 'port_in_use' && (wsPort === undefined || String(status.port) === wsPort)
}

export default function ServerSettings() {
  const [saved, setSaved] = useState<FormState | null>(null)
  const [form, setForm] = useState<FormState | null>(null)
  const [isLoading, setIsLoading] = useState(true)
  const [isSaving, setIsSaving] = useState(false)
  const [fetchError, setFetchError] = useState(false)
  const [feedStatus, setFeedStatus] = useState<MarketDataStatus | undefined>()
  // The OpenAlgo server: the installer set these and nginx is the way in (W7).
  const [setByInstaller, setSetByInstaller] = useState(false)

  const fetchCurrent = useCallback(async () => {
    setIsLoading(true)
    setFetchError(false)
    try {
      const settings = await serverSettingsApi.get()
      setFeedStatus(settings.ws_status)
      setSetByInstaller(settings.edition === 'server')
      const current = toForm(settings)
      setSaved(current)
      setForm(current)
    } catch {
      setFetchError(true)
      showToast.error('Could not load the server settings. Try again.')
    } finally {
      setIsLoading(false)
    }
  }, [])

  useEffect(() => {
    fetchCurrent()
  }, [fetchCurrent])

  const update = (patch: Partial<FormState>) => setForm((f) => (f ? { ...f, ...patch } : f))

  const setLan = (enabled: boolean) => {
    if (!form) return
    // Swap the loopback default for "all interfaces" and back, but leave an
    // address the user typed themselves alone.
    const swap = (host: string) => {
      if (enabled && host === LOOPBACK) return ALL_INTERFACES
      if (!enabled && host === ALL_INTERFACES) return LOOPBACK
      return host
    }
    update({ lan_enabled: enabled, http_host: swap(form.http_host), ws_host: swap(form.ws_host) })
  }

  const handleSave = async () => {
    if (!form) return
    const problem = validateServerSettings(form)
    if (problem) {
      showToast.error(problem)
      return
    }
    setIsSaving(true)
    try {
      const res = await serverSettingsApi.save({
        http_host: form.http_host.trim(),
        http_port: Number(form.http_port),
        ws_host: form.ws_host.trim(),
        ws_port: Number(form.ws_port),
        lan_enabled: form.lan_enabled,
      })
      if (res.status === 'success') {
        const next = res.data ? toForm(res.data) : form
        if (res.data) setFeedStatus(res.data.ws_status)
        setSaved(next)
        setForm(next)
        showToast.success(res.message || 'Server settings saved.')
      } else {
        showToast.error(res.message || 'The server settings were not saved. Try again.')
      }
    } catch (error) {
      const message = error instanceof Error && error.message ? error.message : ''
      showToast.error(message || 'The server settings were not saved. Try again.')
    } finally {
      setIsSaving(false)
    }
  }

  const isModified =
    form !== null && saved !== null && JSON.stringify(form) !== JSON.stringify(saved)
  const portChanged = form !== null && saved !== null && form.http_port !== saved.http_port

  const field = (name: AddressField) => {
    const { id, label, port } = ADDRESS_FIELDS[name]
    return (
      <SettingRow key={id} id={id} label={label}>
        <Input
          id={id}
          className="h-11 font-mono md:h-9 md:max-w-64"
          inputMode={port ? 'numeric' : undefined}
          value={form?.[name] ?? ''}
          onChange={(e) => update({ [name]: e.target.value })}
          readOnly={setByInstaller}
          autoComplete="off"
        />
      </SettingRow>
    )
  }

  return (
    <div data-page-flush aria-busy={isLoading || undefined}>
      <h1 className="sr-only">Server Settings</h1>
      <Card className="border-0 border-b">
        <CardHeader>
          <CardTitle>
            <h2>Where OpenAlgo listens</h2>
          </CardTitle>
        </CardHeader>
        <CardContent className="p-0">
          <p className="flex items-start gap-2 border-b border-grid px-(--card-pad) py-3 text-sm leading-5 text-text-2">
            <Server className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <span className="max-w-[80ch]">
              {setByInstaller
                ? 'Where the OpenAlgo server listens behind nginx. Set by the installer: your trading platforms, the Python SDK and broker redirect URLs use your domain. Change the domain with change-domain.sh on the server.'
                : 'Where OpenAlgo Desktop listens for the app, the API, broker logins and the market data feed. Your trading platforms, the Python SDK and broker redirect URLs use these addresses.'}
            </span>
          </p>
          {feedProblem(feedStatus, saved?.ws_port) && (
            <div className={MESSAGE_ROW}>
              <Alert variant="destructive">
                <AlertTriangle aria-hidden="true" />
                <AlertTitle aria-level={3}>Live market data is not running</AlertTitle>
                <AlertDescription>{feedStatus?.message}</AlertDescription>
              </Alert>
            </div>
          )}
          {isLoading ? (
            <div aria-hidden="true">
              {Object.values(ADDRESS_FIELDS).map(({ id }) => (
                <div key={id} className={ROW}>
                  <Skeleton className="h-4 w-32" />
                  <Skeleton className="h-11 w-full md:h-9 md:max-w-64" />
                </div>
              ))}
            </div>
          ) : fetchError || !form ? (
            <div className="space-y-3 px-(--card-pad) py-3">
              <p className="text-sm leading-5">The server settings could not be loaded.</p>
              <Button variant="danger-outline" className={CONTROL} onClick={fetchCurrent}>
                <RefreshCw />
                Retry
              </Button>
            </div>
          ) : (
            <form
              onSubmit={(e) => {
                e.preventDefault()
                handleSave()
              }}
            >
              {!setByInstaller && (
                <div className="flex items-center justify-between gap-4 border-b border-grid px-(--card-pad) py-3">
                  <div className="min-w-0 space-y-0.5">
                    <Label htmlFor="lan-enabled">Allow access from other devices</Label>
                    <p className="max-w-[80ch] text-xs leading-4 text-text-2">
                      Off keeps OpenAlgo Desktop reachable only from this computer. Turn it on to
                      reach it from another device on your network.
                    </p>
                  </div>
                  <Switch id="lan-enabled" checked={form.lan_enabled} onCheckedChange={setLan} />
                </div>
              )}

              {form.lan_enabled && !setByInstaller && (
                <div className={MESSAGE_ROW}>
                  <Alert variant="warning">
                    <AlertTriangle aria-hidden="true" />
                    <AlertTitle aria-level={3}>
                      Anyone on your network can reach the login page
                    </AlertTitle>
                    <AlertDescription>
                      Traffic to other devices is not encrypted: use this only on a network you
                      trust, or reach OpenAlgo through a tunnel with https. Use a strong password
                      and turn on two-factor login in your profile. Leave this off on public or
                      shared networks.
                    </AlertDescription>
                  </Alert>
                </div>
              )}

              {field('http_host')}
              {field('http_port')}
              {field('ws_host')}
              {field('ws_port')}

              {portChanged && (
                <div className={MESSAGE_ROW}>
                  <Alert variant="warning">
                    <AlertTriangle aria-hidden="true" />
                    <AlertTitle aria-level={3}>
                      Update your broker app and trading platforms
                    </AlertTitle>
                    <AlertDescription>
                      A new app port changes the redirect URL your broker app must use and the
                      address your trading platforms and the Python SDK connect to. Update them
                      after saving.
                    </AlertDescription>
                  </Alert>
                </div>
              )}

              {setByInstaller ? (
                <p className="px-(--card-pad) py-3 text-sm leading-5 text-text-2">
                  Set by the installer.
                </p>
              ) : (
                <div className="flex gap-2 px-(--card-pad) py-3">
                  <Button
                    type="submit"
                    className={cn(CONTROL, 'max-md:flex-1')}
                    disabled={isSaving || !isModified}
                  >
                    {isSaving ? <Spinner /> : <Save />}
                    Save
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    className={cn(CONTROL, 'max-md:flex-1')}
                    disabled={isSaving || !isModified}
                    onClick={() => setForm(saved)}
                  >
                    Discard changes
                  </Button>
                </div>
              )}
            </form>
          )}
        </CardContent>
      </Card>
    </div>
  )
}
