/**
 * What a backtest's card in the chat and the run's own page both draw: its
 * figures, its equity against the benchmark, its drawdown and its years (the
 * web's `BacktestCard.tsx`, whose tearsheet is a page of its own making).
 */

import type { ReactNode } from 'react'
import { type BacktestView, polyline, rangeOf } from '@/lib/agent/backtestCard'
import { dateOf, type Pair, pct, rupees } from '@/lib/agent/backtestFormat'

const CHART_WIDTH = 600
const EQUITY_HEIGHT = 150
const DRAWDOWN_HEIGHT = 70

/** The card stands under an answer's own headings, the page under its title. */
export type Heading = 'h2' | 'h4'

export function Section({
  title,
  heading: Title = 'h4',
  children,
}: {
  title: string
  heading?: Heading
  children: ReactNode
}) {
  return (
    <section className="space-y-1.5 border-t border-foreground/[0.08] px-3.5 py-3">
      <Title className="text-[10px] leading-4 font-medium tracking-wide text-muted-foreground uppercase">
        {title}
      </Title>
      {children}
    </section>
  )
}

export function Figure({
  label,
  value,
  note,
  color,
}: {
  label: string
  value: string
  note?: string
  color?: string
}) {
  const tone = color ? { color } : undefined
  return (
    <div className="min-w-0 rounded-[10px] bg-foreground/[0.04] px-2.5 py-2">
      <div className="truncate text-[10px] leading-4 tracking-wide text-muted-foreground uppercase">
        {label}
      </div>
      <div
        className="truncate text-[13px] leading-5 font-semibold tabular-nums text-foreground"
        style={tone}
      >
        {value}
      </div>
      {note && (
        <div className="truncate text-[11px] leading-4 font-medium tabular-nums" style={tone}>
          {note}
        </div>
      )}
    </div>
  )
}

export function EquityChart({ view, heading }: { view: BacktestView; heading?: Heading }) {
  const equity = view.curve.map((point) => point.equity)
  const benchmark = view.curve.map((point) => point.benchmark)
  const hasBenchmark = benchmark.some((value) => value !== null)
  const range = rangeOf(equity, benchmark)
  const first = view.curve[0]
  const last = view.curve[view.curve.length - 1]
  return (
    <Section title="Equity against the benchmark" heading={heading}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] text-muted-foreground">
        <span className="flex items-center gap-1.5">
          <span aria-hidden className="h-0.5 w-3 rounded-full bg-foreground" />
          {view.strategy}
        </span>
        {hasBenchmark && (
          <span className="flex items-center gap-1.5">
            <span aria-hidden className="h-0 w-3 border-t border-dashed border-muted-foreground" />
            {view.benchmark || 'Benchmark'}
            {view.benchmarkReturnPct !== null && ` ${pct(view.benchmarkReturnPct, true)}`}
          </span>
        )}
      </div>
      <div className="relative">
        <svg
          viewBox={`0 0 ${CHART_WIDTH} ${EQUITY_HEIGHT}`}
          preserveAspectRatio="none"
          className="h-[150px] w-full overflow-visible"
          role="img"
          aria-label={`Equity of ${view.strategy} from ${rupees(first?.equity ?? null)} to ${rupees(last?.equity ?? null)}`}
        >
          {hasBenchmark && (
            <polyline
              points={polyline(benchmark, CHART_WIDTH, EQUITY_HEIGHT, range)}
              fill="none"
              className="stroke-muted-foreground"
              strokeWidth={1.25}
              strokeDasharray="4 3"
              vectorEffect="non-scaling-stroke"
            />
          )}
          <polyline
            points={polyline(equity, CHART_WIDTH, EQUITY_HEIGHT, range)}
            fill="none"
            className="stroke-foreground"
            strokeWidth={1.75}
            vectorEffect="non-scaling-stroke"
          />
        </svg>
        <span className="pointer-events-none absolute top-0 left-0 rounded-sm bg-card/80 pr-1 text-[10px] tabular-nums text-muted-foreground">
          {rupees(range.high)}
        </span>
        <span className="pointer-events-none absolute bottom-0 left-0 rounded-sm bg-card/80 pr-1 text-[10px] tabular-nums text-muted-foreground">
          {rupees(range.low)}
        </span>
      </div>
      {first && last && (
        <div className="flex justify-between text-[10px] tabular-nums text-muted-foreground">
          <span>{dateOf(first.time)}</span>
          <span>{dateOf(last.time)}</span>
        </div>
      )}
    </Section>
  )
}

export function DrawdownChart({
  view,
  pair,
  heading,
}: {
  view: BacktestView
  pair: Pair
  heading?: Heading
}) {
  const values = view.curve.map((point) => point.drawdownPct)
  const deepest = Math.min(0, ...values.map((value) => value ?? 0))
  const range = { low: deepest, high: 0 }
  const line = polyline(values, CHART_WIDTH, DRAWDOWN_HEIGHT, range)
  return (
    <Section title="Drawdown" heading={heading}>
      <div className="relative">
        <svg
          viewBox={`0 0 ${CHART_WIDTH} ${DRAWDOWN_HEIGHT}`}
          preserveAspectRatio="none"
          className="h-[70px] w-full overflow-visible"
          role="img"
          aria-label={`Deepest drawdown ${pct(deepest)}`}
        >
          {line && (
            <polygon
              points={`0,0 ${line} ${CHART_WIDTH},0`}
              fill={pair.down}
              fillOpacity={0.22}
              stroke={pair.down}
              strokeWidth={1.25}
              vectorEffect="non-scaling-stroke"
            />
          )}
        </svg>
        <span className="pointer-events-none absolute bottom-0 left-0 rounded-sm bg-card/80 pr-1 text-[10px] tabular-nums text-muted-foreground">
          {pct(deepest)}
        </span>
      </div>
    </Section>
  )
}

export function Years({
  view,
  pair,
  heading,
}: {
  view: BacktestView
  pair: Pair
  heading?: Heading
}) {
  const widest = Math.max(1, ...view.yearly.map((row) => Math.abs(row.returnPct)))
  return (
    <Section title="Year by year" heading={heading}>
      <ul className="space-y-1">
        {view.yearly.map((row) => {
          const width = `${(Math.abs(row.returnPct) / widest) * 50}%`
          const color = row.returnPct >= 0 ? pair.up : pair.down
          return (
            <li key={row.year} className="flex items-center gap-2 text-[11px] tabular-nums">
              <span className="w-9 shrink-0 text-muted-foreground">{row.year}</span>
              <span className="relative h-3 flex-1">
                <span
                  aria-hidden
                  className="absolute inset-y-0 left-1/2 w-px bg-foreground/[0.15]"
                />
                <span
                  data-testid={`year-bar-${row.year}`}
                  className="absolute inset-y-0.5 rounded-[3px]"
                  style={{
                    width,
                    backgroundColor: color,
                    ...(row.returnPct >= 0 ? { left: '50%' } : { right: '50%' }),
                  }}
                />
              </span>
              <span className="w-16 shrink-0 text-right font-medium" style={{ color }}>
                {pct(row.returnPct, true)}
              </span>
            </li>
          )
        })}
      </ul>
    </Section>
  )
}
