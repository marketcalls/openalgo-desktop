// What the P&L Tracker's figures leave out because it could not be read. The
// web leaves it out without a word, so a loss on a carried position could be
// missing from a chart that looks complete.

import { NoteBand } from './NoteBand'

/** What the tracker could not read, as `/pnltracker/api/pnl` sends it. */
export interface PnlLeftOut {
  /** False when the position book could not be read. */
  positionsRead: boolean
  symbols: { symbol: string; exchange: string }[]
}

/** Names shown before the rest are counted. */
const SHOWN = 6

function contracts(symbols: PnlLeftOut['symbols']): string {
  const names = symbols.slice(0, SHOWN).map((s) => `${s.symbol} (${s.exchange})`)
  const more = symbols.length - names.length
  return more > 0 ? `${names.join(', ')} and ${more} more` : names.join(', ')
}

/** Nothing when the figures count everything. */
export function PnlLeftOutNote({ leftOut }: { leftOut: PnlLeftOut | null }) {
  if (!leftOut || (leftOut.positionsRead && leftOut.symbols.length === 0)) return null
  return (
    <NoteBand role="status">
      <p className="font-medium">These figures are not complete.</p>
      {!leftOut.positionsRead && (
        <p>
          Your positions could not be read. Positions carried from earlier days are left out, and
          one you closed today can show as a new position.
        </p>
      )}
      {leftOut.symbols.length > 0 && (
        <p>No price history for {contracts(leftOut.symbols)}: their P&L is left out.</p>
      )}
      <p>Refresh to try again.</p>
    </NoteBand>
  )
}
