// The P&L Tracker's percentage under Current MTM (docs-49). The web divides
// the MTM by a fixed 1,00,000; the desktop reads it against the capital the
// tracker sends: the sandbox's capital in analyzer mode, the account's margin
// (Available Balance plus Utilised) live. With no capital known it shows no
// percentage rather than one against a made-up base.

import { signTone } from '@/components/books-a/bookStyles'
import { cn } from '@/lib/utils'

export type CapitalBasis = 'sandbox' | 'account'

interface MtmPercentOfCapitalProps {
  mtm: number
  /** `null` when it could not be read. */
  capital: number | null
  basis: CapitalBasis | null
}

const BASIS_LABEL: Record<CapitalBasis, string> = {
  sandbox: 'of sandbox capital',
  account: 'of account margin',
}

/** The caption of the Current MTM cell, which sets its size and quiet tone. */
export function MtmPercentOfCapital({ mtm, capital, basis }: MtmPercentOfCapitalProps) {
  if (capital === null || capital <= 0 || !basis) {
    return <span>% not shown: your funds could not be read. Refresh to try again.</span>
  }
  return (
    <>
      <span className={cn('font-mono', signTone(mtm))}>
        {mtm >= 0 ? '+' : ''}
        {((mtm / capital) * 100).toFixed(2)}%
      </span>{' '}
      <span>{BASIS_LABEL[basis]}</span>
    </>
  )
}
