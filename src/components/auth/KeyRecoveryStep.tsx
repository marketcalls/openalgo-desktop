import { ArrowLeft, KeyRound } from 'lucide-react'
import { useState } from 'react'
import { StartFreshCard } from '@/components/auth/StartFreshCard'
import { ACTION, FORM_STACK } from '@/components/sign-in/signInStyles'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Spinner } from '@/components/ui/page-loader'
import type { KeyRecovery } from '@/lib/desktop'
import { cn } from '@/lib/utils'

interface KeyRecoveryStepProps {
  /** The server's reason the keys could not be opened. */
  message: string
  /** The ways out the server offers. */
  recovery: KeyRecovery[]
  isLoading: boolean
  /** Signs in again with what was typed, which reads the keychain once more. */
  onRetry: () => void
  onBack: () => void
  /** Called once a fresh start set the new password, with the message to show. */
  onFreshStart: (message: string) => void
}

/**
 * Desktop-only: the sign-in step when the keys of an earlier build could not
 * be opened (KEY-01). It offers what the server allows, reading the system
 * keychain once more or starting fresh, and holds the start-fresh form.
 */
export function KeyRecoveryStep({
  message,
  recovery,
  isLoading,
  onRetry,
  onBack,
  onFreshStart,
}: KeyRecoveryStepProps) {
  const [fresh, setFresh] = useState(false)

  if (fresh) {
    return (
      <div className={FORM_STACK}>
        <StartFreshCard reason="keychain" onDone={onFreshStart} />
        <Button
          type="button"
          variant="ghost"
          className={cn(ACTION, 'w-full')}
          onClick={() => setFresh(false)}
        >
          <ArrowLeft />
          Back
        </Button>
      </div>
    )
  }

  return (
    <div className={FORM_STACK}>
      <Alert variant="destructive">
        <KeyRound aria-hidden="true" />
        <AlertTitle>Your keys could not be opened</AlertTitle>
        <AlertDescription>{message}</AlertDescription>
      </Alert>
      {recovery.includes('retry_keychain') && (
        <Button
          type="button"
          className={cn(ACTION, 'w-full')}
          onClick={onRetry}
          disabled={isLoading}
        >
          {isLoading ? (
            <>
              <Spinner />
              Waiting for the keychain...
            </>
          ) : (
            'Allow the keychain once and retry'
          )}
        </Button>
      )}
      {recovery.includes('start_fresh') && (
        <Button
          type="button"
          variant="outline"
          className={cn(ACTION, 'w-full')}
          onClick={() => setFresh(true)}
          disabled={isLoading}
        >
          Start fresh
        </Button>
      )}
      <Button
        type="button"
        variant="ghost"
        className={cn(ACTION, 'w-full')}
        onClick={onBack}
        disabled={isLoading}
      >
        <ArrowLeft />
        Back
      </Button>
    </div>
  )
}
