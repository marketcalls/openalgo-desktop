import { type ClassValue, clsx } from 'clsx'
import { twMerge } from 'tailwind-merge'

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

/** A negative number and nothing else: "-1+cmd" is not one. */
const NEGATIVE_NUMBER = /^-\d+(?:\.\d+)?$/

/**
 * One cell of a CSV export. Text that a spreadsheet would run as a formula is
 * given a leading single quote.
 *
 * Desktop: a number is never text, so a loss stays a number that can be added
 * up, where the web writes '-1250.5. A cell the guard touched is also put in
 * quotes when it needs them: the web leaves "=1,=2" bare, and the part after
 * the comma becomes a cell of its own with no guard.
 */
export function sanitizeCSV(value: string | number | null | undefined): string {
  if (value === null || value === undefined) return ''
  if (typeof value === 'number') return Number.isFinite(value) ? String(value) : ''
  return csvQuoted(/^[=+\-@\t\r]/.test(value) && !NEGATIVE_NUMBER.test(value) ? `'${value}` : value)
}

/** One cell of a CSV file, in quotes when it holds a comma, a quote or a line break. */
export function csvQuoted(cell: string): string {
  return /[",\n\r]/.test(cell) ? `"${cell.replace(/"/g, '""')}"` : cell
}

/**
 * Returns a currency formatter bound to the active broker.
 * - deltaexchange, coindcx → USD ($)
 * - all other brokers  → INR (₹)
 */
export function makeFormatCurrency(broker?: string | null): (value: number) => string {
  const isUSD = broker === 'deltaexchange' || broker === 'coindcx'
  return (value: number) =>
    isUSD
      ? new Intl.NumberFormat('en-US', {
          style: 'currency',
          currency: 'USD',
          minimumFractionDigits: 2,
        }).format(value)
      : new Intl.NumberFormat('en-IN', {
          style: 'currency',
          currency: 'INR',
          minimumFractionDigits: 2,
        }).format(value)
}
