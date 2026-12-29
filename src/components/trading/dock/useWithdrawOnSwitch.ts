import { useEffect, useInsertionEffect, useRef } from 'react'
import { type AppMode, onModeChange } from '@/stores/themeStore'
import { toast } from '@/utils/toast'

const NAMES: Record<AppMode, string> = { live: 'Live', analyzer: 'Sandbox' }

/**
 * Desktop: takes an open question back when OpenAlgo changes between Live and
 * Sandbox, and says so. It was asked about the positions or orders of the mode
 * before: answered now, a question that named the sandbox would act at the
 * broker.
 */
export function useWithdrawOnSwitch(open: boolean, withdraw: () => void): void {
  const latest = useRef(withdraw)
  useInsertionEffect(() => {
    latest.current = withdraw
  })
  useEffect(() => {
    if (!open) return
    return onModeChange((now) => {
      latest.current()
      const before = NAMES[now === 'live' ? 'analyzer' : 'live']
      // Not showToast: its messages can be switched off, and this one says that nothing was sent.
      toast.warning(
        `OpenAlgo changed to ${NAMES[now]} while you were asked about ${before}. Nothing was sent.`
      )
    })
  }, [open])
}
