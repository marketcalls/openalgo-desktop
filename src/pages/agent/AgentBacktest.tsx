/**
 * One backtest the Agent ran, on a page of its own: `/agent/backtests/<run>`
 * (desktop only; the web serves an HTML page from the run's own route).
 */

import { useQuery } from '@tanstack/react-query'
import { isAxiosError } from 'axios'
import { ArrowLeft, BarChart3, FileDown } from 'lucide-react'
import { useMemo } from 'react'
import { Link, useParams } from 'react-router'
import { readBacktestRun } from '@/api/agentBacktests'
import { BacktestTearsheet } from '@/components/agent/backtest/BacktestTearsheet'
import { AppChrome } from '@/components/layout/AppChrome'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/empty-state'
import { Spinner } from '@/components/ui/page-loader'
import { rupees } from '@/lib/agent/backtestFormat'
import { type BacktestReport, readReport } from '@/lib/agent/backtestReport'

/** What the run was, under its name. */
function asked(report: BacktestReport): string {
  return [
    `${report.exchange}:${report.symbol}`,
    report.interval,
    `${report.start} to ${report.end}`,
    `capital ${rupees(report.capital)}`,
    report.positionSize,
  ]
    .filter(Boolean)
    .join(', ')
}

/** Why there is nothing to show: a run that is gone is not a failure to try again. */
function Missing({ gone, onRetry }: { gone: boolean; onRetry: () => void }) {
  return (
    <EmptyState
      icon={BarChart3}
      titleAs="h2"
      title={gone ? 'This backtest is not here' : 'This backtest could not be opened'}
      description={
        gone
          ? 'It was not run from your account, or it is older than the newest 200 that OpenAlgo keeps.'
          : 'OpenAlgo did not answer. Try again in a moment.'
      }
      action={
        gone ? undefined : (
          <Button size="sm" variant="outline" onClick={onRetry}>
            Try again
          </Button>
        )
      }
    />
  )
}

export default function AgentBacktest() {
  const { run = '' } = useParams()
  const kept = useQuery({
    queryKey: ['agent', 'backtest', run],
    queryFn: () => readBacktestRun(run),
    // A run never changes; it may only go.
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  })
  const report = useMemo(() => readReport(run, kept.data), [run, kept.data])
  const gone = kept.isSuccess || (isAxiosError(kept.error) && kept.error.response?.status === 404)

  return (
    <AppChrome fill>
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
        <header className="flex min-h-11 shrink-0 items-center gap-3 border-b border-line px-1.5 [--tw-border-style:var(--rule-style)] xl:px-2.5">
          <Button asChild variant="ghost" size="sm" className="max-md:h-11">
            <Link to="/agent">
              <ArrowLeft aria-hidden />
              Back to chat
            </Link>
          </Button>
          <div className="min-w-0 flex-1 py-1.5">
            <h1 className="truncate text-base leading-5 font-semibold text-foreground">
              {report ? `Backtest: ${report.strategy}` : 'Backtest'}
            </h1>
            {report && <p className="truncate text-xs leading-4 text-text-2">{asked(report)}</p>}
          </div>
          {report?.tradesUrl && (
            <Button asChild variant="outline" size="sm" className="max-md:h-11">
              <a href={report.tradesUrl} download>
                <FileDown aria-hidden />
                Trades CSV
              </a>
            </Button>
          )}
        </header>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-5xl">
            {kept.isPending && (
              <output className="flex items-center justify-center gap-2 py-16 text-sm text-text-2">
                <Spinner />
                Opening the backtest
              </output>
            )}
            {!kept.isPending && !report && (
              <Missing gone={gone} onRetry={() => void kept.refetch()} />
            )}
            {report && <BacktestTearsheet report={report} />}
          </div>
        </div>
      </div>
    </AppChrome>
  )
}
