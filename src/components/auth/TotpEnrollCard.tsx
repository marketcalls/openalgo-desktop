import { Loader2, ShieldCheck } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

/** What the sign-in answers once the authenticator is set up. */
export interface SignedIn {
  broker?: string
  redirect?: string
}

interface TotpEnrollCardProps {
  /** The sign-in completed with the first code. */
  onSignedIn: (data: SignedIn) => void
  /** The pending sign-in is gone (expired or refused): back to the password. */
  onRestart: (message: string) => void
}

interface Seed {
  qr: string | null
  secret: string
}

const RESTART = 'Sign in again to set up two-factor sign-in.'

/** The JSON body of a refusal, or nothing when it has none. */
async function readBody(r: Response): Promise<{ message?: string; redirect?: string }> {
  try {
    return await r.json()
  } catch {
    return {}
  }
}

async function readMessage(r: Response): Promise<string | undefined> {
  return (await readBody(r)).message
}

/**
 * The OpenAlgo server requires two-factor sign-in (docs/server-build.md,
 * W6). After setup, and after a reset, the first sign-in sets up an
 * authenticator here before anything else opens: the server shows the
 * enrollment code to the sign-in whose password it just checked, and the
 * first code from the app completes the sign-in.
 */
export function TotpEnrollCard({ onSignedIn, onRestart }: TotpEnrollCardProps) {
  const [seed, setSeed] = useState<Seed | null>(null)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // react-doctor-disable-next-line react-doctor/no-fetch-in-effect -- runs once per onRestart (stable), drops the reply after unmount through `current`, and reads the body only after its status
  useEffect(() => {
    let current = true
    const load = async () => {
      const r = await fetch('/auth/login/totp-setup', { credentials: 'include' })
      if (!r.ok) {
        const refused = await readMessage(r)
        if (current) onRestart(refused || RESTART)
        return
      }
      const data = await r.json()
      if (!current) return
      if (typeof data.totp_secret !== 'string') {
        onRestart(RESTART)
        return
      }
      setSeed({
        qr: typeof data.qr_code === 'string' ? data.qr_code : null,
        secret: data.totp_secret,
      })
    }
    load().catch(() => {
      if (current) onRestart(RESTART)
    })
    return () => {
      current = false
    }
  }, [onRestart])

  const onSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      const csrf = await fetch('/auth/csrf-token', { credentials: 'include' })
      if (!csrf.ok) throw new Error('no csrf token')
      const { csrf_token } = await csrf.json()
      const response = await fetch('/auth/login/totp-setup', {
        method: 'POST',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json', 'X-CSRFToken': csrf_token },
        body: JSON.stringify({ totp_code: code }),
      })
      if (!response.ok) {
        const body = await readBody(response)
        if (response.status === 401 && body.redirect === '/login') {
          onRestart(body.message || RESTART)
          return
        }
        setError(body.message || 'That code did not match. Try the code your app shows now.')
        setCode('')
        return
      }
      onSignedIn(await response.json())
    } catch {
      setError('Two-factor sign-in could not be set up. Try again.')
    } finally {
      setBusy(false)
    }
  }

  if (!seed) {
    return (
      <div className="flex justify-center py-6">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" aria-label="Loading" />
      </div>
    )
  }

  return (
    <form onSubmit={onSubmit} className="space-y-4">
      <Alert>
        <ShieldCheck className="h-4 w-4" />
        <AlertTitle>Set up two-factor sign-in</AlertTitle>
        <AlertDescription>
          The OpenAlgo server asks for a code from an authenticator app at every sign-in. Scan this
          code with Google Authenticator, Microsoft Authenticator, Authy or a similar app, then
          enter the 6-digit code it shows.
        </AlertDescription>
      </Alert>
      {seed.qr && (
        <div className="flex justify-center">
          <img
            src={`data:image/png;base64,${seed.qr}`}
            alt="Authenticator setup code"
            className="h-48 w-48 rounded bg-white p-2"
          />
        </div>
      )}
      <div className="space-y-1 text-sm">
        <p className="text-muted-foreground">Or enter this key in the app:</p>
        <p className="break-all rounded bg-muted p-2 text-center font-mono">{seed.secret}</p>
      </div>
      <div className="space-y-2">
        <Label htmlFor="totp_enroll_code">Code from the app</Label>
        <Input
          id="totp_enroll_code"
          inputMode="numeric"
          autoComplete="one-time-code"
          pattern="[0-9]{6}"
          maxLength={6}
          placeholder="123456"
          value={code}
          onChange={(e) => setCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
          disabled={busy}
          required
          className="font-mono text-center text-lg tracking-widest"
        />
      </div>
      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <Button type="submit" className="w-full" disabled={busy || code.length !== 6}>
        {busy ? (
          <>
            <Loader2 className="mr-2 h-4 w-4 animate-spin" />
            Checking...
          </>
        ) : (
          'Turn on two-factor sign-in'
        )}
      </Button>
    </form>
  )
}
