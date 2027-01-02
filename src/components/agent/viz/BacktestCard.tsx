/**
 * A backtest's result, in the conversation.
 *
 * Drawn from the run's own result (`run_backtest`), never from the model's
 * words: the header, the strip of figures, the equity curve against the
 * benchmark, the drawdown, each year's return, the best and worst trades, and
 * the code that ran. Up and down take the chart theme's green and red, so a
 * year in the red reads the same here as a falling candle on `/charts`, in
 * light, dark and Analyzer mode alike.
 *
 * The tearsheet opens in a tab of its own and the trades download as CSV, both
 * only for the run's owner. In the `/charts` panel, a run on the chart's own
 * instrument can put its trades on that chart with the marks the chart's backtest
 * draws.
 *
 * Desktop: the tearsheet is the app's own page (`pages/agent/AgentBacktest.tsx`),
 * and the app window, which has no tabs, opens it in place. What the page shares
 * is in `BacktestParts.tsx` and `lib/agent/backtestFormat.ts`, and the charges'
 * source and the warnings are in `BacktestBasis.tsx`.
 */

import { BarChart3, Code2, FileDown, MapPin, SquareArrowOutUpRight } from 'lucide-react'
import { useMemo, useState } from 'react'
import { Link } from 'react-router'
import {
  type BacktestTrade,
  type BacktestView,
  isOnChart,
  readBacktest,
} from '@/lib/agent/backtestCard'
import { day, type Pair, pct, ratio, rupees, toneOf, usePair } from '@/lib/agent/backtestFormat'
import { useBacktestOnChart } from '@/lib/agent/backtestOnChart'
import { isDesktopShell } from '@/lib/desktop'
import { chartMarkersFrom } from '@/lib/trading/backtestMarkers'
import { cn } from '@/lib/utils'
import { BacktestBasis } from './BacktestBasis'
import { DrawdownChart, EquityChart, Figure, Section, Years } from './BacktestParts'

function Strip({ view, pair }: { view: BacktestView; pair: Pair }) {
  const m = view.metrics
  const trades = m.trades === null ? '-' : String(m.trades)
  const open = m.openTrades ? ` (+${m.openTrades} open)` : ''
  return (
    <div className="grid grid-cols-2 gap-1.5 px-3.5 pb-3 @md:grid-cols-4 @2xl:grid-cols-5">
      <Figure label="Net profit" value={rupees(m.netProfit)} color={toneOf(m.netProfit, pair)} />
      <Figure
        label="Before charges"
        value={rupees(m.netProfitBefore)}
        color={toneOf(m.netProfitBefore, pair)}
      />
      <Figure
        label="Return"
        value={pct(m.totalReturnPct, true)}
        color={toneOf(m.totalReturnPct, pair)}
      />
      <Figure label="CAGR" value={pct(m.cagrPct, true)} color={toneOf(m.cagrPct, pair)} />
      <Figure
        label="Max drawdown"
        value={pct(m.maxDrawdownPct)}
        note={m.maxDrawdownAmount === null ? undefined : rupees(m.maxDrawdownAmount)}
        color={m.maxDrawdownPct ? pair.down : undefined}
      />
      <Figure label="Trades" value={`${trades}${open}`} />
      <Figure label="Win rate" value={pct(m.winRatePct)} />
      <Figure label="Profit factor" value={ratio(m.profitFactor)} />
      <Figure label="Sharpe" value={ratio(m.sharpe)} />
      <Figure label="Exposure" value={pct(m.exposurePct)} />
      <Figure label="Charges" value={rupees(m.totalCosts)} />
    </div>
  )
}

function TradeRows({
  title,
  trades,
  pair,
}: {
  title: string
  trades: BacktestTrade[]
  pair: Pair
}) {
  if (trades.length === 0) return null
  return (
    <div className="min-w-0">
      <div className="mb-1 text-[11px] font-medium text-foreground">{title}</div>
      <ul className="space-y-1">
        {trades.map((trade) => (
          <li
            key={`${trade.entryTime}-${trade.exitTime}`}
            className="flex items-baseline justify-between gap-2 text-[11px] tabular-nums"
          >
            <span className="min-w-0 truncate text-muted-foreground">
              {day(trade.entryTime)} to {day(trade.exitTime)}
            </span>
            <span className="shrink-0 font-medium" style={{ color: toneOf(trade.netPnl, pair) }}>
              {rupees(trade.netPnl)} ({pct(trade.returnPct, true)})
            </span>
          </li>
        ))}
      </ul>
    </div>
  )
}

const ACTION =
  'inline-flex h-7 items-center gap-1.5 rounded-[8px] border border-foreground/[0.1] px-2.5 text-[11px] font-medium text-foreground transition-colors hover:bg-foreground/[0.05] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring'

function Actions({
  view,
  showingCode,
  onCode,
}: {
  view: BacktestView
  showingCode: boolean
  onCode: () => void
}) {
  const chart = useBacktestOnChart()
  const [marked, setMarked] = useState<boolean | null>(null)
  const onThisChart = chart !== null && view.markers.length > 0 && isOnChart(view, chart.chart())
  return (
    <div className="flex flex-wrap items-center gap-1.5 border-t border-foreground/[0.08] px-3.5 py-2.5">
      {view.tearsheetUrl && (
        <Link
          to={view.tearsheetUrl}
          target={isDesktopShell() ? undefined : '_blank'}
          rel="noopener noreferrer"
          className={ACTION}
        >
          <SquareArrowOutUpRight className="h-3.5 w-3.5" aria-hidden />
          Tearsheet
        </Link>
      )}
      {view.tradesUrl && (
        <a href={view.tradesUrl} download className={ACTION}>
          <FileDown className="h-3.5 w-3.5" aria-hidden />
          Trades CSV
        </a>
      )}
      {view.code && (
        <button type="button" onClick={onCode} aria-expanded={showingCode} className={ACTION}>
          <Code2 className="h-3.5 w-3.5" aria-hidden />
          {showingCode ? 'Hide code' : 'View code'}
        </button>
      )}
      {onThisChart && chart && (
        <button
          type="button"
          className={ACTION}
          onClick={() => setMarked(chart.mark(chartMarkersFrom(view.markers)))}
        >
          <MapPin className="h-3.5 w-3.5" aria-hidden />
          Show trades on chart
        </button>
      )}
      {marked === false && (
        <span className="text-[11px] text-muted-foreground">No chart took the marks.</span>
      )}
    </div>
  )
}

export interface BacktestCardProps {
  spec: Record<string, unknown>
  title?: string
  className?: string
}

/**
 * Draw a backtest's result card, or nothing when its spec cannot be read.
 *
 * @param spec - The `spec` of a `backtest` viz item.
 * @param className - Extra classes on the card.
 */
export function BacktestCard({ spec, className }: BacktestCardProps) {
  const view = useMemo(() => readBacktest(spec), [spec])
  const pair = usePair()
  const [showingCode, setShowingCode] = useState(false)
  if (!view) return null
  const subtitle = [
    `${view.exchange}:${view.symbol}`,
    view.interval,
    view.start && view.end ? `${view.start} to ${view.end}` : '',
  ].filter(Boolean)
  return (
    <div
      className={cn(
        '@container my-3 min-w-0 overflow-hidden rounded-[14px] border border-foreground/[0.08] bg-card text-foreground',
        className
      )}
    >
      <header className="flex items-start gap-2.5 px-3.5 pt-3 pb-2.5">
        <span className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-foreground/[0.05]">
          <BarChart3 className="h-4 w-4 text-muted-foreground" aria-hidden />
        </span>
        <div className="min-w-0">
          <div className="truncate text-[13px] leading-5 font-semibold">
            Backtest: {view.strategy}
          </div>
          <div className="text-[11px] leading-4 text-muted-foreground">{subtitle.join(' · ')}</div>
          <div className="text-[11px] leading-4 text-muted-foreground">
            Capital {rupees(view.capital)}
            {view.positionSize ? `, ${view.positionSize}` : ''}
          </div>
        </div>
      </header>
      <Strip view={view} pair={pair} />
      <BacktestBasis view={view} />
      {view.curve.length > 1 && <EquityChart view={view} />}
      {view.curve.length > 1 && <DrawdownChart view={view} pair={pair} />}
      {view.yearly.length > 0 && <Years view={view} pair={pair} />}
      {(view.bestTrades.length > 0 || view.worstTrades.length > 0) && (
        <Section title="Best and worst trades">
          <div className="grid gap-3 @md:grid-cols-2">
            <TradeRows title="Best" trades={view.bestTrades} pair={pair} />
            <TradeRows title="Worst" trades={view.worstTrades} pair={pair} />
          </div>
        </Section>
      )}
      {showingCode && (
        <pre className="max-h-80 overflow-auto border-t border-foreground/[0.08] bg-foreground/[0.03] px-3.5 py-2.5 font-mono text-[11px] leading-relaxed">
          <code>{view.code}</code>
        </pre>
      )}
      <Actions
        view={view}
        showingCode={showingCode}
        onCode={() => setShowingCode((shown) => !shown)}
      />
    </div>
  )
}
