import { ArrowLeft } from 'lucide-react'
import { Link, useNavigate } from 'react-router'
// Desktop: account reset when the trader wants to start over completely.
import { ResetAccountCard } from '@/components/auth/ResetAccountCard'
// Desktop: a forgotten password is replaced by setting a new one.
import { StartFreshCard } from '@/components/auth/StartFreshCard'
import { PlateTitle, SignInFrame, SignInSplit } from '@/components/sign-in/SignInFrame'
import { FORM_STACK, MICRO, RULE } from '@/components/sign-in/signInStyles'
import { cn } from '@/lib/utils'
import { showToast } from '@/utils/toast'

/**
 * Desktop departure from the web page (KEY-01, maintainer decision
 * 2026-10-13). The web resets a password with an email and an authenticator
 * code. OpenAlgo Desktop locks the authenticator secret, saved broker keys
 * and the API key with the password itself, so nothing can check a code or
 * open those values while the password is lost. A new password keeps the
 * account, settings and history, and the locked values are set up again.
 * The frame, the divider and the way back are the web page's.
 */
export default function ResetPassword() {
  const navigate = useNavigate()

  const onDone = (message: string) => {
    showToast.success(message, 'system')
    navigate('/login', { replace: true })
  }

  return (
    <SignInFrame>
      <SignInSplit
        head={<PlateTitle>Reset Password</PlateTitle>}
        panel={
          <div className={FORM_STACK}>
            <StartFreshCard reason="forgot" onDone={onDone} />

            <div className="flex items-center gap-3">
              <span className={cn('flex-1 border-t border-line', RULE)} />
              <span className={MICRO}>OR</span>
              <span className={cn('flex-1 border-t border-line', RULE)} />
            </div>

            <div className="text-center">
              <Link
                to="/login"
                className="inline-flex h-11 items-center gap-1 rounded-sm text-sm leading-5 text-foreground hover:text-text-2 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring lg:h-auto"
              >
                <ArrowLeft aria-hidden="true" className="size-4" />
                Back to Login
              </Link>
            </div>

            <ResetAccountCard />
          </div>
        }
      />
    </SignInFrame>
  )
}
