/**
 * A backtest's own page, read from what the app kept of the run
 * (`agent/backtest/report.rs`). It has the card's fields, and every figure, month
 * and trade beside them.
 */

import { asNumber, asRecord, asText } from '@/components/agent/viz/spec'
import { type BacktestView, readBacktest } from './backtestCard'
import { pct, ratio, rupees } from './backtestFormat'

export interface ReportTrade {
  entryTime: string
  exitTime: string
  side: string
  quantity: number | null
  entryPrice: number | null
  exitPrice: number | null
  charges: number | null
  netPnl: number | null
  returnPct: number | null
  exitReason: string
}

export interface ReportMonths {
  year: string
  /** January to December, `null` where the run has no day. */
  months: (number | null)[]
}

export interface Row {
  label: string
  value: string
}

export interface BacktestReport extends BacktestView {
  figures: { title: string; rows: Row[] }[]
  charges: Row[]
  months: ReportMonths[]
  trades: ReportTrade[]
  /** Trades of the run, of which `trades` are the newest. */
  tradesInAll: number
  inputs: Row[]
  /** Where the bars came from, how many they are, and their days. */
  data: string
}

type Shown = (value: number | null) => string

const count: Shown = (value) => (value === null ? '-' : String(value))
const days: Shown = (value) => (value === null ? '-' : `${ratio(value)} days`)
const percent: Shown = (value) => pct(value)

const FIGURES: [string, [string, string, Shown][]][] = [
  [
    'Result',
    [
      ['Net profit', 'net_profit', rupees],
      ['Before charges', 'net_profit_before_charges', rupees],
      ['Charges', 'total_costs', rupees],
      ['End equity', 'end_equity', rupees],
      ['Return', 'total_return_pct', percent],
      ['CAGR', 'cagr_pct', percent],
      ['Exposure', 'exposure_pct', percent],
      ['Turnover', 'turnover', rupees],
    ],
  ],
  [
    'Risk',
    [
      ['Max drawdown', 'max_drawdown_pct', percent],
      ['Max drawdown in rupees', 'max_drawdown_amount', rupees],
      ['Its length', 'max_drawdown_days', days],
      ['Longest time below a high', 'longest_drawdown_days', days],
      ['Volatility', 'volatility_pct', percent],
      ['Sharpe', 'sharpe', ratio],
      ['Sortino', 'sortino', ratio],
      ['Calmar', 'calmar', ratio],
      ['Best month', 'best_month_pct', percent],
      ['Worst month', 'worst_month_pct', percent],
    ],
  ],
  [
    'Trades',
    [
      ['Closed trades', 'trades', count],
      ['Still open', 'open_trades', count],
      ['Win rate', 'win_rate_pct', percent],
      ['Profit factor', 'profit_factor', ratio],
      ['Expectancy', 'expectancy', rupees],
      ['Average win', 'average_win', rupees],
      ['Average loss', 'average_loss', rupees],
      ['Largest win', 'largest_win', rupees],
      ['Largest loss', 'largest_loss', rupees],
      ['Wins in a row', 'max_consecutive_wins', count],
      ['Losses in a row', 'max_consecutive_losses', count],
      ['Average holding time', 'average_holding_days', days],
    ],
  ],
]

const CHARGES: Record<string, string> = {
  brokerage: 'Brokerage',
  stt: 'STT or CTT',
  exchange_charges: 'Exchange charges',
  sebi_charges: 'SEBI charges',
  stamp_duty: 'Stamp duty',
  gst: 'GST',
  total_charges: 'All charges',
}

function list(value: unknown): unknown[] {
  return Array.isArray(value) ? value : []
}

function figuresOf(value: unknown): BacktestReport['figures'] {
  const metrics = asRecord(value) ?? {}
  return FIGURES.map(([title, rows]) => ({
    title,
    rows: rows.map(([label, key, shown]) => ({ label, value: shown(asNumber(metrics[key])) })),
  }))
}

function monthsOf(value: unknown): ReportMonths[] {
  const years = new Map<string, (number | null)[]>()
  for (const entry of list(value)) {
    const [year, month, returned] = list(entry).map(asNumber)
    if (!year || !month || month > 12) continue
    const months = years.get(String(year)) ?? Array<number | null>(12).fill(null)
    months[month - 1] = returned ?? null
    years.set(String(year), months)
  }
  return [...years].map(([year, months]) => ({ year, months }))
}

function tradesOf(value: unknown): ReportTrade[] {
  return list(value).flatMap((entry) => {
    const row = asRecord(entry)
    if (!row) return []
    return [
      {
        entryTime: asText(row.entry_time) ?? '',
        exitTime: asText(row.exit_time) ?? '',
        side: asText(row.side) ?? '',
        quantity: asNumber(row.quantity),
        entryPrice: asNumber(row.entry_price),
        exitPrice: asNumber(row.exit_price),
        charges: asNumber(row.charges),
        netPnl: asNumber(row.net_pnl),
        returnPct: asNumber(row.return_pct),
        exitReason: asText(row.exit_reason) ?? '',
      },
    ]
  })
}

function chargesOf(value: unknown): Row[] {
  const lines = asRecord(value) ?? {}
  return Object.entries(CHARGES).map(([key, label]) => ({
    label,
    value: rupees(asNumber(lines[key])),
  }))
}

function inputsOf(value: unknown): Row[] {
  return list(value).flatMap((entry) => {
    const input = asRecord(entry)
    const label = asText(input?.name)
    return label ? [{ label, value: String(input?.value ?? '-') }] : []
  })
}

function dataOf(value: unknown): string {
  const data = asRecord(value)
  const bars = asNumber(data?.bars)
  if (bars === null) return ''
  const from = asText(data?.source)
  const [first, last] = [asText(data?.first), asText(data?.last)]
  const read = first && last ? `, ${first} to ${last}` : ''
  return `${bars} bars read${from ? ` from ${from}` : ''}${read}, the ones before the start only to ready the indicators.`
}

/** Read a kept run, or `null` when it is not one. */
export function readReport(run: string, kept: unknown): BacktestReport | null {
  const record = asRecord(kept)
  const view = record && readBacktest(record)
  if (!record || !view) return null
  const trades = tradesOf(record.trades)
  return {
    ...view,
    tradesUrl: `/agent/api/backtests/${encodeURIComponent(run)}/trades`,
    figures: figuresOf(record.metrics),
    charges: view.rateCard ? chargesOf(record.charges) : [],
    months: monthsOf(record.monthly),
    trades,
    tradesInAll: asNumber(record.trades_in_all) ?? trades.length,
    inputs: inputsOf(record.inputs),
    data: dataOf(record.data),
  }
}
