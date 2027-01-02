/**
 * One backtest in full: the page its card's Tearsheet opens (desktop only).
 *
 * The web serves an HTML page its engine writes, with scripts of its own; here it
 * is a page of the app, drawn from the numbers the app kept of the run, so nothing
 * of a run is ever a script.
 */

import { BacktestBasis } from '@/components/agent/viz/BacktestBasis'
import {
  DrawdownChart,
  EquityChart,
  Figure,
  Section,
  Years,
} from '@/components/agent/viz/BacktestParts'
import { KeyValueList } from '@/components/ui/key-value-list'
import { ScrollBox } from '@/components/ui/scroll-box'
import {
  Table,
  TableBody,
  TableCaption,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { type Pair, pct, ratio, rupees, toneOf, usePair } from '@/lib/agent/backtestFormat'
import type { BacktestReport, ReportMonths, ReportTrade } from '@/lib/agent/backtestReport'

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']

function Months({ months, pair }: { months: ReportMonths[]; pair: Pair }) {
  return (
    <Table className="text-xs">
      <TableCaption className="sr-only">Return of each month in percent</TableCaption>
      <TableHeader>
        <TableRow>
          <TableHead>Year</TableHead>
          {MONTHS.map((month) => (
            <TableHead key={month} className="text-right">
              {month}
            </TableHead>
          ))}
        </TableRow>
      </TableHeader>
      <TableBody>
        {months.map((row) => (
          <TableRow key={row.year}>
            <TableCell>{row.year}</TableCell>
            {MONTHS.map((month, index) => {
              const value = row.months[index] ?? null
              return (
                <TableCell
                  key={month}
                  className="text-right tabular-nums"
                  style={{ color: toneOf(value, pair) }}
                >
                  {value === null ? '' : ratio(value)}
                </TableCell>
              )
            })}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}

/** When a trade was opened or closed, without the seconds nobody trades by. */
const moment = (stamp: string) => stamp.slice(0, 16)

function Trades({ trades, pair }: { trades: ReportTrade[]; pair: Pair }) {
  return (
    <ScrollBox className="max-h-96 overflow-auto">
      <Table className="text-xs">
        <TableCaption className="sr-only">Trades, newest first</TableCaption>
        <TableHeader>
          <TableRow>
            {['Entry', 'Exit', 'Side'].map((name) => (
              <TableHead key={name}>{name}</TableHead>
            ))}
            {['Quantity', 'Entry price', 'Exit price', 'Charges', 'Net profit', 'Return'].map(
              (name) => (
                <TableHead key={name} className="text-right">
                  {name}
                </TableHead>
              )
            )}
            <TableHead>Exit reason</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {trades.map((trade) => (
            <TableRow key={`${trade.entryTime}-${trade.exitTime}-${trade.side}-${trade.netPnl}`}>
              <TableCell className="whitespace-nowrap">{moment(trade.entryTime)}</TableCell>
              <TableCell className="whitespace-nowrap">
                {trade.exitTime ? moment(trade.exitTime) : 'Open'}
              </TableCell>
              <TableCell>{trade.side}</TableCell>
              <TableCell className="text-right tabular-nums">{trade.quantity ?? '-'}</TableCell>
              <TableCell className="text-right tabular-nums">{ratio(trade.entryPrice)}</TableCell>
              <TableCell className="text-right tabular-nums">{ratio(trade.exitPrice)}</TableCell>
              <TableCell className="text-right tabular-nums">{rupees(trade.charges)}</TableCell>
              <TableCell
                className="text-right tabular-nums"
                style={{ color: toneOf(trade.netPnl, pair) }}
              >
                {rupees(trade.netPnl)}
              </TableCell>
              <TableCell className="text-right tabular-nums">
                {pct(trade.returnPct, true)}
              </TableCell>
              <TableCell>{trade.exitReason}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  )
}

function Headline({ report, pair }: { report: BacktestReport; pair: Pair }) {
  const m = report.metrics
  return (
    <div className="grid grid-cols-2 gap-1.5 px-3.5 py-3 @2xl:grid-cols-5">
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
      <Figure
        label="Max drawdown"
        value={pct(m.maxDrawdownPct)}
        color={m.maxDrawdownPct ? pair.down : undefined}
      />
      <Figure label="Trades" value={m.trades === null ? '-' : String(m.trades)} />
    </div>
  )
}

export function BacktestTearsheet({ report }: { report: BacktestReport }) {
  const pair = usePair()
  const trades = [...report.trades].reverse()
  const shown =
    report.tradesInAll > trades.length
      ? `Trades, the newest ${trades.length} of ${report.tradesInAll}`
      : 'Trades'
  return (
    <div className="@container bg-card text-foreground">
      <Headline report={report} pair={pair} />
      <BacktestBasis view={report} />
      {report.curve.length > 1 && <EquityChart view={report} heading="h2" />}
      {report.curve.length > 1 && <DrawdownChart view={report} pair={pair} heading="h2" />}
      <div className="grid @3xl:grid-cols-3">
        {report.figures.map((group) => (
          <Section key={group.title} title={group.title} heading="h2">
            <KeyValueList items={group.rows} density={28} />
          </Section>
        ))}
      </div>
      {report.yearly.length > 0 && <Years view={report} pair={pair} heading="h2" />}
      {report.months.length > 0 && (
        <Section title="Month by month, in percent" heading="h2">
          <Months months={report.months} pair={pair} />
        </Section>
      )}
      {trades.length > 0 && (
        <Section title={shown} heading="h2">
          <Trades trades={trades} pair={pair} />
        </Section>
      )}
      <div className="grid @3xl:grid-cols-2">
        {report.charges.length > 0 && (
          <Section title="Charges" heading="h2">
            <KeyValueList items={report.charges} density={28} />
          </Section>
        )}
        {report.inputs.length > 0 && (
          <Section title="Inputs it ran with" heading="h2">
            <KeyValueList items={report.inputs} density={28} />
          </Section>
        )}
      </div>
      {report.code && (
        <Section title="Code that ran" heading="h2">
          <ScrollBox className="max-h-96 overflow-auto">
            <pre className="font-mono text-[11px] leading-relaxed">
              <code>{report.code}</code>
            </pre>
          </ScrollBox>
        </Section>
      )}
      <p className="border-t border-foreground/[0.08] px-3.5 py-3 text-[11px] leading-4 text-muted-foreground">
        {report.data} Past results do not guarantee future returns.
      </p>
    </div>
  )
}
