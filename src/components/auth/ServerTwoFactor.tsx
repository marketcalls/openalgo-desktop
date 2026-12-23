import { useEffect, useState } from 'react'
import { webClient } from '@/api/client'
import { FIELD_STACK } from '@/components/sign-in/signInStyles'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Spinner } from '@/components/ui/page-loader'
import { showToast } from '@/utils/toast'

/**
 * Desktop-only, for the OpenAlgo server's Profile TOTP tab: two-factor
 * sign-in is off until the trader turns it on here (docs/server-build.md,
 * W6). Unlike the desktop's tab, the server never shows the seed stored at
 * setup: turning it on asks for the password again, which answers with a
 * new key and QR code shown once (never cached), and only a code from the
 * app switches it on. Turning it off asks for the password and a code.
 */

interface Enrollment {
  totp_secret: string
  qr_code: string | null
}

function reason(err: unknown, fallback: string): string {
  return err instanceof Error && err.message ? err.message : fallback
}

/**
 * Whether two-factor sign-in is on could not be read. The card says that and
 * nothing else: shown as "Off", it asked a trader who has it on to set up a
 * second authenticator.
 */
function StatusNotRead({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <Card className="border-0 border-b">
      <CardHeader>
        <CardTitle>Two-factor sign-in</CardTitle>
      </CardHeader>
      <CardContent className="space-y-4">
        <Alert variant="destructive">
          <AlertDescription>{message}</AlertDescription>
        </Alert>
        <Button type="button" variant="outline" onClick={onRetry}>
          Try again
        </Button>
      </CardContent>
    </Card>
  )
}

export default function ServerTwoFactor() {
  const [on, setOn] = useState<boolean | null>(null)
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [enrollment, setEnrollment] = useState<Enrollment | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  const load = async () => {
    setError('')
    try {
      const r = await webClient.get<{ totp_required_for_login?: boolean }>('/auth/2fa/status')
      setOn(r.data.totp_required_for_login === true)
    } catch {
      setError('OpenAlgo could not read whether two-factor sign-in is on. Try again in a moment.')
    }
  }

  // biome-ignore lint/correctness/useExhaustiveDependencies: one-time status load on mount; load has no reactive inputs
  useEffect(() => {
    load()
  }, [])

  const send = async (path: string, body: Record<string, string>, fallback: string) => {
    setBusy(true)
    setError('')
    try {
      return await webClient.post(path, body)
    } catch (err) {
      setError(reason(err, fallback))
      return null
    } finally {
      setBusy(false)
    }
  }

  const start = async (e: React.FormEvent) => {
    e.preventDefault()
    const r = await send(
      '/auth/2fa/enroll',
      { password },
      'Two-factor sign-in could not be started. Try again.'
    )
    setPassword('')
    if (r) setEnrollment(r.data as Enrollment)
  }

  const confirm = async (e: React.FormEvent) => {
    e.preventDefault()
    const r = await send(
      '/auth/2fa/enroll/confirm',
      { totp_code: code },
      'The code could not be checked. Try again.'
    )
    setCode('')
    if (r) {
      // The server's answer is what says it is on, not another read.
      setOn(true)
      setEnrollment(null)
      showToast.success('Two-factor sign-in is on.', 'system')
    }
  }

  const turnOff = async (e: React.FormEvent) => {
    e.preventDefault()
    const r = await send(
      '/auth/2fa/off',
      { password, totp_code: code },
      'Two-factor sign-in could not be turned off. Try again.'
    )
    setPassword('')
    setCode('')
    if (r) {
      setOn(false)
      showToast.success('Two-factor sign-in is off.', 'system')
    }
  }

  if (on === null) {
    if (error) return <StatusNotRead message={error} onRetry={load} />
    return (
      <div className="flex items-center justify-center py-6">
        <Spinner size={24} className="text-text-2" />
        <output className="sr-only">Loading</output>
      </div>
    )
  }

  return (
    <Card className="border-0 border-b">
      <CardHeader>
        <CardTitle>Two-factor sign-in</CardTitle>
        <CardDescription>
          {on
            ? 'On: every sign-in asks for your password and a code from your authenticator app.'
            : 'Off: sign-in asks for your password only. Turning it on is recommended for a server reachable from the internet.'}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}

        {!on && !enrollment && (
          <form onSubmit={start} className="space-y-4">
            <div className={FIELD_STACK}>
              <Label htmlFor="tf-start-password">Your current password</Label>
              <Input
                id="tf-start-password"
                type="password"
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </div>
            <Button type="submit" disabled={busy || password === ''}>
              Turn on two-factor sign-in
            </Button>
          </form>
        )}

        {!on && enrollment && (
          <form onSubmit={confirm} className="space-y-4">
            <p className="text-sm leading-5">
              Scan this QR code with an authenticator app (Google Authenticator, Microsoft
              Authenticator, Authy, 1Password and others), then enter the code it shows. This key is
              shown once: if you leave the page, start again for a new one.
            </p>
            {enrollment.qr_code && (
              <div className="flex justify-center">
                <div className="rounded-md border border-line bg-white p-4">
                  <img
                    src={`data:image/png;base64,${enrollment.qr_code}`}
                    alt="Authenticator QR code"
                    className="size-48"
                  />
                </div>
              </div>
            )}
            <p className="text-sm leading-5 text-text-2">
              Or add it by hand with this key:{' '}
              <code className="rounded-sm bg-raised px-1 py-px font-mono text-xs break-all text-foreground">
                {enrollment.totp_secret}
              </code>
            </p>
            <div className={FIELD_STACK}>
              <Label htmlFor="tf-confirm-code">Code from the app</Label>
              <Input
                id="tf-confirm-code"
                inputMode="numeric"
                autoComplete="one-time-code"
                maxLength={6}
                value={code}
                onChange={(e) => setCode(e.target.value.replace(/\D/g, ''))}
              />
            </div>
            <Button type="submit" disabled={busy || code.length !== 6}>
              Confirm and turn on
            </Button>
          </form>
        )}

        {on && (
          <form onSubmit={turnOff} className="space-y-4">
            <div className={FIELD_STACK}>
              <Label htmlFor="tf-off-password">Your current password</Label>
              <Input
                id="tf-off-password"
                type="password"
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </div>
            <div className={FIELD_STACK}>
              <Label htmlFor="tf-off-code">Code from the app</Label>
              <Input
                id="tf-off-code"
                inputMode="numeric"
                autoComplete="one-time-code"
                maxLength={6}
                value={code}
                onChange={(e) => setCode(e.target.value.replace(/\D/g, ''))}
              />
            </div>
            <Button
              type="submit"
              variant="outline"
              disabled={busy || password === '' || code.length !== 6}
            >
              Turn off two-factor sign-in
            </Button>
            <p className="text-sm leading-5 text-text-2">
              Lost the phone with the app? Connect to the server over SSH and run{' '}
              <code className="font-mono">sudo openalgo-ctl two-factor off</code>, which asks for
              your password.
            </p>
          </form>
        )}
      </CardContent>
    </Card>
  )
}
