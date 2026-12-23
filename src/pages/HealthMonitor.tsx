/**
 * Health Monitor Dashboard
 *
 * Real-time infrastructure health monitoring:
 * - File Descriptors
 * - Memory Usage
 * - Database Connections
 * - WebSocket Connections
 * - Thread Usage
 *
 * Auto-refreshes every 10 seconds
 *
 * The two history charts are drawn by openalgo-charts, the engine /trading
 * uses, driven the way the other read-only charts drive it (`BacktestChart`,
 * `CandleViz`): `createChart` on a host div and the app's theme tokens through
 * `buildChartTheme`, applied again with `setTheme` when the theme changes.
 *
 * The history arrives as ISO timestamps with their +05:30 offset, so
 * `Date.parse` already yields real UTC and that is what the engine is handed.
 * The engine labels its axis and crosshair in IST by default, which is why
 * there is no time formatter here: one that added 5h30m on top would label
 * every point 5h30m late.
 */

import { Activity, Download, RefreshCw } from 'lucide-react'
import {
  type Chart,
  type ChartTheme,
  createChart,
  type PriceFormat,
  type SeriesApi,
} from 'openalgo-charts'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import {
  acknowledgeAlert,
  type CurrentMetrics,
  exportMetricsCSV,
  type HealthAlert,
  type HealthStats,
  type HistoricalMetric,
  hasHealthSamples,
  resolveAlert,
} from '@/api/health'
import { AppHealthCards } from '@/components/desktop/health/AppHealthCards'
import { FeedConnectionsCard } from '@/components/desktop/health/FeedConnectionsCard'
import {
  CELL,
  ListRow,
  Panel,
  RowField,
  SkeletonListRows,
  STATUS_DOT,
  type Status,
  StatusIcon,
} from '@/components/desktop/health/HealthParts'
import { HostPanels } from '@/components/desktop/health/HostPanels'
import { NoHealthSamples } from '@/components/desktop/health/NoHealthSamples'
import { NotRefreshed, NotRefreshedCard } from '@/components/desktop/health/NotRefreshed'
import {
  formatAge,
  type SampleFreshness,
  sampleFreshness,
} from '@/components/desktop/health/sampleFreshness'
import { UnconfirmedOrders } from '@/components/desktop/health/UnconfirmedOrders'
import {
  type HealthRead,
  notReadYet,
  REFRESH_INTERVAL_MS,
  useHealthReads,
} from '@/components/desktop/health/useHealthReads'
import { HEAD } from '@/components/log-pages/parts'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { CardContent } from '@/components/ui/card'
import { type KeyValueItem, KeyValueList } from '@/components/ui/key-value-list'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { useMediaQuery } from '@/hooks/useMediaQuery'
import { BELOW_LG_QUERY } from '@/lib/breakpoints'
import { MISSING, RULE } from '@/lib/classes'
import { readTime } from '@/lib/readTime'
import { buildChartTheme, resolveCssColor } from '@/lib/trading/chartTheme'
import { cn } from '@/lib/utils'
import { type AppMode, type ThemeMode, useThemeStore } from '@/stores/themeStore'
import { showToast } from '@/utils/toast'

const AUTO_REFRESH_INTERVAL = REFRESH_INTERVAL_MS // 10 seconds
const HISTORY_HOURS = 24
const CHART_HOURS = 6
const MAX_CHART_POINTS = 1200
const NO_HISTORY: HistoricalMetric[] = []
const NO_ALERTS: HealthAlert[] = []

// Only a figure in trouble takes a colour; a passing one stays in ink.
const STATUS_VALUE: Record<Status, string> = {
  pass: 'text-foreground',
  warn: 'text-warning',
  fail: 'text-loss',
  unknown: 'text-text-2',
}

const STATUS_BAND: Record<Status, string> = {
  pass: 'bg-profit-soft border-profit/40',
  warn: 'bg-warning-soft border-warning/40',
  fail: 'bg-loss-soft border-loss/40',
  unknown: 'bg-raised border-line',
}

const STATUS_TAG = {
  pass: 'profit',
  warn: 'warning',
  fail: 'loss',
  unknown: 'secondary',
} as const satisfies Record<Status, string>

const ALERT_ROW: Record<HealthAlert['severity'], string> = {
  warn: 'bg-warning-soft',
  fail: 'bg-loss-soft',
}

/** A button in an alert's row: 24 px, and a 44 px target on a phone. */
const ROW_ACTION = 'max-md:h-11 max-md:px-[15px] max-md:text-sm'

interface MetricCellProps {
  title: string
  value: string | number
  subtitle?: string
  status: Status
  loading?: boolean
  className?: string
}

/** One figure of the metric strip: status dot and label, the value, its caption. */
function MetricCell({ title, value, subtitle, status, loading, className }: MetricCellProps) {
  return (
    <div
      className={cn(
        'flex min-w-0 flex-col gap-1 border-r border-b border-line px-3 py-3 xl:px-4',
        RULE,
        className
      )}
    >
      <span className="flex items-start gap-1.5 text-xs leading-4 font-medium tracking-[0.06em] text-text-3 uppercase font-stretch-[90%]">
        <span
          aria-hidden="true"
          className={cn('mt-[5px] size-1.5 shrink-0 rounded-full', STATUS_DOT[status])}
        />
        {title}
      </span>
      {loading ? (
        <>
          <Skeleton className="my-1 h-4 w-20" />
          <Skeleton className="h-3 w-16" />
        </>
      ) : (
        <>
          <span className={cn('font-mono text-lg leading-6 font-medium', STATUS_VALUE[status])}>
            {value}
          </span>
          {subtitle && <span className="truncate text-xs leading-4 text-text-3">{subtitle}</span>}
        </>
      )}
    </div>
  )
}

/** A warning or failure count takes its colour only when there is one. */
function flagged(count: number, tone: string): ReactNode {
  return count > 0 ? <span className={tone}>{count}</span> : count
}

const IST_TIME_ZONE = 'Asia/Kolkata'

function formatIstDateTime(timestamp: string, options?: Intl.DateTimeFormatOptions): string {
  const date = new Date(timestamp)
  if (Number.isNaN(date.getTime())) return '--'
  return new Intl.DateTimeFormat('en-IN', {
    timeZone: IST_TIME_ZONE,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: true,
    ...options,
  }).format(date)
}

function formatIstTime(timestamp: string): string {
  return formatIstDateTime(timestamp, { year: undefined, month: undefined, day: undefined })
}

/** Each metric keeps its own line colour in every theme, so the two charts read apart. */
const FD_LINE_COLOR = '#3b82f6'
const MEMORY_LINE_COLOR = '#10b981'

/** One history chart: the engine instance, its line, and the div it draws into. */
interface MetricChart {
  chart: Chart
  series: SeriesApi
  host: HTMLDivElement
}

/**
 * The chart theme for one metric line.
 *
 * The app's chart theme, with two changes for a chart that sits inside a card:
 * the card's own background rather than the page's, and the current-value tag
 * in the line's colour rather than the up and down pair, which reads a price
 * moving and not a count. The tag's text colour stays the theme's, because the
 * engine prints the crosshair's pills in it too.
 */
function metricChartTheme(mode: ThemeMode, appMode: AppMode, line: string): ChartTheme {
  return {
    ...buildChartTheme(mode, appMode),
    background: resolveCssColor('var(--card)'),
    lastPriceUp: line,
    lastPriceDown: line,
  }
}

/** Create one read-only metric chart in `host`. */
function createMetricChart(
  host: HTMLDivElement,
  line: string,
  label: string,
  priceFormat: PriceFormat
): MetricChart {
  const { mode, appMode } = useThemeStore.getState()
  const chart = createChart(host, {
    theme: metricChartTheme(mode, appMode, line),
    ariaLabel: label,
    // A dashboard tile, not a workspace: the keyboard belongs to the page and a
    // hover zoom rail is more chrome than a 300px chart has room for.
    shortcuts: false,
    timeNavigator: false,
    // The corner mark sits on the line in a chart this small, as it does on the
    // backtest panel's chart.
    branding: false,
    grid: { vertLines: false, horzLines: false },
  })
  const series = chart.addSeries('line', {
    style: {
      color: line,
      lineWidth: 2,
      priceLineVisible: false,
      lastValueVisible: true,
    },
    priceFormat,
  })
  return { chart, series, host }
}

/** Destroy one metric chart and empty its host, so a remount starts on a clean div. */
function destroyMetricChart(entry: MetricChart | null) {
  if (!entry) return
  entry.chart.destroy()
  entry.host.innerHTML = ''
}

export default function HealthMonitor() {
  // Desktop: each read keeps its last answer and says when a refresh of it
  // failed, instead of all or nothing (PROD-PAR-01).
  const { reads, refresh } = useHealthReads(CHART_HOURS, HISTORY_HOURS)
  const currentMetrics = reads.current.data
  const historicalMetrics = reads.history.data ?? NO_HISTORY
  const stats = reads.stats.data
  const alerts = reads.alerts.data ?? NO_ALERTS
  const [loading, setLoading] = useState(true)
  const [refreshing, setRefreshing] = useState(false)
  const [autoRefresh, setAutoRefresh] = useState(true)
  const [tabVisible, setTabVisible] = useState(true)

  // Chart refs
  const fdChartContainerRef = useRef<HTMLDivElement>(null)
  const memoryChartContainerRef = useRef<HTMLDivElement>(null)
  const fdChartRef = useRef<MetricChart | null>(null)
  const memoryChartRef = useRef<MetricChart | null>(null)
  const mode = useThemeStore((state) => state.mode)
  const appMode = useThemeStore((state) => state.appMode)
  // Below 1024 the tables read as rows; the test environment answers false and keeps the tables.
  const listRows = useMediaQuery(BELOW_LG_QUERY)

  // Fetch all data
  const fetchData = async (displayToast = false) => {
    try {
      setRefreshing(true)

      // Desktop: resolves to how many reads failed; it never rejects.
      const failed = await refresh()

      if (failed > 0) {
        showToast.error(
          'Could not read part of the health page. What it could not read is marked.',
          'monitoring'
        )
      } else if (displayToast) {
        showToast.success('Metrics refreshed', 'monitoring')
      }
    } finally {
      setLoading(false)
      setRefreshing(false)
    }
  }

  // Initial load
  // biome-ignore lint/correctness/useExhaustiveDependencies: one-time fetch on mount; fetchData is recreated every render but only calls module-level APIs and setters, so adding it would refire on every render.
  useEffect(() => {
    fetchData()
    // react-doctor-disable-next-line react-doctor/exhaustive-deps -- one fetch on mount: fetchData only calls refresh from useHealthReads, which depends on the module constants CHART_HOURS and HISTORY_HOURS alone and so never changes, plus state setters; no closure it reads can go stale
  }, [])

  // Auto-refresh
  // biome-ignore lint/correctness/useExhaustiveDependencies: interval should be recreated only when autoRefresh/tabVisible change; fetchData is recreated every render but reads no reactive closure state, so adding it would needlessly tear down and rebuild the interval on every render.
  useEffect(() => {
    if (!autoRefresh || !tabVisible) return

    const interval = setInterval(() => {
      fetchData()
    }, AUTO_REFRESH_INTERVAL)

    return () => clearInterval(interval)
    // react-doctor-disable-next-line react-doctor/exhaustive-deps -- the interval is rebuilt only when autoRefresh or tabVisible change: fetchData only calls refresh from useHealthReads, which depends on the module constants CHART_HOURS and HISTORY_HOURS alone and so never changes, plus state setters; no closure it reads can go stale
  }, [autoRefresh, tabVisible])

  // Pause refresh when tab is hidden
  useEffect(() => {
    const handleVisibility = () => {
      setTabVisible(!document.hidden)
    }

    handleVisibility()
    document.addEventListener('visibilitychange', handleVisibility)
    return () => document.removeEventListener('visibilitychange', handleVisibility)
  }, [])

  // Create the charts on the first history that arrives, then redraw them from
  // every refresh. The theme is read once, at creation; later changes are the
  // re-theme effect's job, so the charts are never rebuilt for one.
  useEffect(() => {
    if (!historicalMetrics.length) return

    if (fdChartContainerRef.current && !fdChartRef.current) {
      // File descriptors are a count, so the axis and the readouts are integers.
      fdChartRef.current = createMetricChart(
        fdChartContainerRef.current,
        FD_LINE_COLOR,
        'File descriptors over the last 6 hours',
        { type: 'custom', formatter: (value: number) => Math.round(value).toString() }
      )
    }

    if (memoryChartContainerRef.current && !memoryChartRef.current) {
      memoryChartRef.current = createMetricChart(
        memoryChartContainerRef.current,
        MEMORY_LINE_COLOR,
        'Memory usage in MB over the last 6 hours',
        { type: 'price', precision: 2, minMove: 0.01 }
      )
    }

    // Update chart data
    if (fdChartRef.current && memoryChartRef.current) {
      // Real UTC seconds: the timestamps carry their own +05:30 offset.
      const rawData = historicalMetrics.map((m) => ({
        time: Math.floor(new Date(m.timestamp).getTime() / 1000),
        fd: m.fd_count,
        mem: m.memory_rss_mb,
      }))

      const downsampleFactor =
        rawData.length > MAX_CHART_POINTS ? Math.ceil(rawData.length / MAX_CHART_POINTS) : 1

      const fdData = []
      const memoryData = []
      for (let i = 0; i < rawData.length; i += downsampleFactor) {
        const point = rawData[i]
        fdData.push({ time: point.time, value: point.fd })
        memoryData.push({ time: point.time, value: point.mem })
      }

      fdChartRef.current.series.setData(fdData)
      memoryChartRef.current.series.setData(memoryData)
    }
  }, [historicalMetrics])

  // Re-theme the charts in place when the theme or the app mode changes.
  useEffect(() => {
    fdChartRef.current?.chart.setTheme(metricChartTheme(mode, appMode, FD_LINE_COLOR))
    memoryChartRef.current?.chart.setTheme(metricChartTheme(mode, appMode, MEMORY_LINE_COLOR))
  }, [mode, appMode])

  // Cleanup charts
  useEffect(() => {
    return () => {
      destroyMetricChart(fdChartRef.current)
      fdChartRef.current = null
      destroyMetricChart(memoryChartRef.current)
      memoryChartRef.current = null
    }
  }, [])

  const handleAcknowledgeAlert = async (alertId: number) => {
    try {
      await acknowledgeAlert(alertId)
      showToast.success('Alert acknowledged', 'monitoring')
      fetchData()
    } catch (_error) {
      showToast.error('Failed to acknowledge alert', 'monitoring')
    }
  }

  // Desktop: alerts only the trader settles (lost records, missed prices,
  // bans) can be resolved here; the others OpenAlgo resolves itself.
  const handleResolveAlert = async (alertId: number) => {
    try {
      await resolveAlert(alertId)
      showToast.success('Alert resolved', 'monitoring')
      fetchData()
    } catch (_error) {
      showToast.error('Could not resolve the alert. Try again.', 'monitoring')
    }
  }

  const handleExport = () => {
    window.open(exportMetricsCSV(24), '_blank', 'noopener,noreferrer')
    showToast.success('Exporting metrics to CSV', 'monitoring')
  }

  // Desktop: a missing or stale sample is UNKNOWN, never the PASS it last showed.
  // A WARN or FAIL last read stays, with when it was read, after a failed refresh.
  const { overallStatus, verdictReadAt, sampleAge, staleReason, cardStatus } = sampleFreshness(
    reads.current
  )
  const samples = stats && hasHealthSamples(stats) ? stats : null

  return (
    <div data-page-flush className="flex min-w-0 flex-col">
      <div
        className={cn(
          'flex flex-col gap-3 border-b border-line bg-surface px-3 py-3 md:min-h-12 md:flex-row md:items-center md:gap-4 md:py-2 xl:px-4',
          RULE
        )}
      >
        <h1 className="sr-only">System Health Monitor</h1>
        <p className="min-w-0 flex-1 text-sm leading-5 text-text-2 md:truncate">
          Real-time infrastructure monitoring • Updates every 10 seconds
        </p>
        <div className="grid auto-cols-fr grid-flow-col gap-2 md:flex md:shrink-0 md:items-center">
          <Button
            variant="outline"
            className="max-md:h-11"
            onClick={() => fetchData(true)}
            disabled={refreshing || loading}
          >
            <RefreshCw className={cn(refreshing && 'animate-spin')} />
            Refresh
          </Button>
          {/* A state, not an action: on reads as the current thing, in the accent. */}
          <Button
            variant="outline"
            className={cn(
              'max-md:h-11',
              autoRefresh &&
                'border-brand bg-brand-soft text-brand hover:bg-brand-soft hover:text-brand active:bg-brand-soft'
            )}
            onClick={() => setAutoRefresh(!autoRefresh)}
            disabled={loading}
          >
            <Activity />
            Auto: {autoRefresh ? 'ON' : 'OFF'}
          </Button>
          <Button
            variant="outline"
            className="max-md:h-11"
            onClick={handleExport}
            disabled={loading}
          >
            <Download />
            Export CSV
          </Button>
        </div>
      </div>

      {(currentMetrics || staleReason) && (
        <div
          className={cn(
            'flex flex-wrap items-center gap-x-3 gap-y-0.5 border-b px-3 py-2.5 xl:px-4',
            RULE,
            STATUS_BAND[overallStatus]
          )}
        >
          <StatusIcon status={overallStatus} />
          <p className="text-sm leading-5 font-semibold text-foreground">
            System Status: {overallStatus.toUpperCase()}
            {verdictReadAt !== null && ` when last read at ${readTime(verdictReadAt)}`}
          </p>
          {currentMetrics && (
            <p className="text-xs leading-4 text-text-2 max-md:basis-full max-md:pl-7">
              Last updated (IST):{' '}
              <span className="font-mono">{formatIstDateTime(currentMetrics.timestamp)}</span>
              {sampleAge !== null && ` (${formatAge(sampleAge)})`}
            </p>
          )}
          {staleReason && (
            <p className="basis-full pl-7 text-xs leading-4 text-text-2">{staleReason}</p>
          )}
        </div>
      )}

      {/* What asks for action sits under the status it explains. */}
      <UnconfirmedOrders read={reads.held} onResolved={() => fetchData()} />
      <NotRefreshedCard title="Active Alerts" read={reads.alerts} what="the alerts" />
      {alerts.length > 0 && (
        <AlertsPanel
          read={reads.alerts}
          alerts={alerts}
          onAcknowledge={handleAcknowledgeAlert}
          onResolve={handleResolveAlert}
        />
      )}

      <MetricStrip
        loading={notReadYet(reads.current)}
        currentMetrics={currentMetrics}
        cardStatus={cardStatus}
      />

      <AppHealthCards read={reads.current}>
        <FeedConnectionsCard read={reads.current} />
      </AppHealthCards>

      <div className="overflow-hidden">
        <div className="-mr-px grid lg:grid-cols-2">
          <Panel
            title="File Descriptors (6h)"
            description="Historical FD usage over the last 6 hours"
          >
            <NotRefreshed read={reads.history} what="this chart" />
            <CardContent>
              <div ref={fdChartContainerRef} className="h-[200px] w-full xl:h-60" />
            </CardContent>
          </Panel>
          <Panel
            title="Memory Usage (6h)"
            description="Historical memory consumption in MB over the last 6 hours"
          >
            <NotRefreshed read={reads.history} what="this chart" />
            <CardContent>
              <div ref={memoryChartContainerRef} className="h-[200px] w-full xl:h-60" />
            </CardContent>
          </Panel>
        </div>
      </div>

      <NotRefreshedCard title="Statistics" read={reads.stats} what="the statistics" />
      <NoHealthSamples stats={stats} />
      {(samples || notReadYet(reads.stats)) && (
        <StatsPanels loading={notReadYet(reads.stats)} stats={samples} />
      )}

      <HostPanels read={reads.current} listRows={listRows} />

      <RecentMetricsPanel read={reads.history} listRows={listRows} />
    </div>
  )
}

/** Unacknowledged and acknowledged alerts, tinted by severity. */
function AlertsPanel({
  read,
  alerts,
  onAcknowledge,
  onResolve,
}: {
  read: HealthRead<HealthAlert[]>
  alerts: HealthAlert[]
  onAcknowledge: (alertId: number) => void
  onResolve: (alertId: number) => void
}) {
  return (
    <Panel
      title={`Active Alerts (${alerts.length})`}
      titleClassName="text-loss"
      description="System health alerts requiring attention"
      className="border-r-0"
    >
      <NotRefreshed read={read} what="the alerts" />
      <ul>
        {alerts.map((alert) => (
          <li
            key={alert.id}
            className={cn(
              'flex flex-col gap-2 border-b border-grid px-3 py-2 last:border-b-0 md:flex-row md:items-center md:gap-3 xl:px-4',
              ALERT_ROW[alert.severity]
            )}
          >
            <div className="flex min-w-0 flex-1 items-start gap-3">
              <span className="mt-0.5">
                <StatusIcon status={alert.severity} />
              </span>
              <div className="min-w-0">
                <p className="text-sm leading-5 font-medium text-foreground">
                  {alert.alert_type.replace(/_/g, ' ').toUpperCase()}
                </p>
                <p className="text-xs leading-4 text-text-2">{alert.message}</p>
              </div>
            </div>
            <div className="flex shrink-0 gap-2 empty:hidden max-md:ml-7">
              {!alert.acknowledged && (
                <Button
                  variant="outline"
                  size="xs"
                  className={ROW_ACTION}
                  onClick={() => onAcknowledge(alert.id)}
                >
                  Acknowledge
                </Button>
              )}
              {alert.resolvable && (
                <Button
                  variant="outline"
                  size="xs"
                  className={ROW_ACTION}
                  onClick={() => onResolve(alert.id)}
                >
                  Resolve
                </Button>
              )}
            </div>
          </li>
        ))}
      </ul>
    </Panel>
  )
}

const METRIC_TITLES = [
  'File Descriptors',
  'Memory Usage',
  'Database Connections',
  'WebSocket Connections',
  'Active Threads',
] as const

/** The five live figures, each with its status dot; skeletons until the first answer. */
function MetricStrip({
  loading,
  currentMetrics,
  cardStatus,
}: {
  loading: boolean
  currentMetrics: CurrentMetrics | null
  cardStatus: SampleFreshness['cardStatus']
}) {
  return (
    <div className="overflow-hidden">
      <div className="-mr-px grid grid-cols-2 md:grid-cols-5">
        {currentMetrics ? (
          <LiveMetricCells metrics={currentMetrics} cardStatus={cardStatus} />
        ) : (
          METRIC_TITLES.map((title, index) => (
            <MetricCell
              key={title}
              title={title}
              value={MISSING}
              status="unknown"
              loading={loading}
              className={cn(index === 4 && 'max-md:col-span-2')}
            />
          ))
        )}
      </div>
    </div>
  )
}

/** Shown as Process Handles where the host reports no descriptor limit. */
function FileDescriptorCell({ fd, status }: { fd: CurrentMetrics['fd']; status: Status }) {
  return (
    <MetricCell
      title={fd.limit == null ? 'Process Handles' : 'File Descriptors'}
      value={fd.limit != null ? `${fd.count} / ${fd.limit}` : `${fd.count}`}
      subtitle={
        fd.limit != null
          ? `${(fd.usage_percent ?? 0).toFixed(1)}% used`
          : `threshold: ${fd.status === 'pass' ? 'OK' : fd.status}`
      }
      status={status}
    />
  )
}

function LiveMetricCells({
  metrics,
  cardStatus,
}: {
  metrics: CurrentMetrics
  cardStatus: SampleFreshness['cardStatus']
}) {
  const { fd, memory, database, websocket, threads } = metrics
  return (
    <>
      <FileDescriptorCell fd={fd} status={cardStatus(fd.status)} />
      <MetricCell
        title="Memory Usage"
        value={`${(memory.rss_mb ?? 0).toFixed(1)} MB`}
        subtitle={`${(memory.percent ?? 0).toFixed(1)}% of system`}
        status={cardStatus(memory.status)}
      />
      <MetricCell
        title="Database Connections"
        value={database.total ?? MISSING}
        subtitle="Active connections"
        status={cardStatus(database.status)}
      />
      <MetricCell
        title="WebSocket Connections"
        value={websocket.total ?? MISSING}
        subtitle={`${websocket.total_symbols} symbols`}
        status={cardStatus(websocket.status)}
      />
      <MetricCell
        title="Active Threads"
        value={threads.count ?? MISSING}
        subtitle={threads.stuck > 0 ? `${threads.stuck} stuck` : 'None stuck'}
        status={cardStatus(threads.status)}
        className="max-md:col-span-2"
      />
    </>
  )
}

/**
 * The 24 h figures in four panels. Values are skeletons while the first read runs; a read that
 * failed leaves stats null, and each value then reads as the missing dash, never as loading.
 */
function StatsPanels({ loading, stats }: { loading: boolean; stats: HealthStats | null }) {
  const pending = <Skeleton className="ml-auto h-3 w-12" />
  const statsList = (items: KeyValueItem[]) => (
    <CardContent className="py-1">
      <KeyValueList
        density={28}
        items={loading && !stats ? items.map((item) => ({ ...item, value: pending })) : items}
      />
    </CardContent>
  )
  return (
    <div className="overflow-hidden">
      <div className="-mr-px grid md:grid-cols-2 xl:grid-cols-4">
        <Panel title="File Descriptor Stats">
          {statsList([
            { label: 'Current:', value: stats?.fd.current },
            { label: 'Average:', value: stats?.fd.avg.toFixed(1) },
            { label: 'Min / Max:', value: stats && `${stats.fd.min} / ${stats.fd.max}` },
            { label: 'Warnings:', value: stats && flagged(stats.fd.warn_count, 'text-warning') },
            { label: 'Failures:', value: stats && flagged(stats.fd.fail_count, 'text-loss') },
          ])}
        </Panel>
        <Panel title="Memory Stats">
          {statsList([
            { label: 'Current:', value: stats && `${stats.memory.current_mb.toFixed(1)} MB` },
            { label: 'Average:', value: stats && `${stats.memory.avg_mb.toFixed(1)} MB` },
            {
              label: 'Min / Max:',
              value:
                stats && `${stats.memory.min_mb.toFixed(1)} / ${stats.memory.max_mb.toFixed(1)} MB`,
            },
            {
              label: 'Warnings:',
              value: stats && flagged(stats.memory.warn_count, 'text-warning'),
            },
            { label: 'Failures:', value: stats && flagged(stats.memory.fail_count, 'text-loss') },
          ])}
        </Panel>
        <Panel title="Connection Stats">
          {statsList([
            { label: 'DB Current:', value: stats?.database.current },
            { label: 'DB Average:', value: stats?.database.avg.toFixed(1) },
            { label: 'WS Current:', value: stats?.websocket.current },
            { label: 'WS Average:', value: stats?.websocket.avg.toFixed(1) },
            { label: 'Threads:', value: stats?.threads.current },
          ])}
        </Panel>
        <Panel title="Status Summary">
          {statsList([
            {
              label: 'Overall (Pass/Warn/Fail):',
              value: stats?.status?.overall
                ? `${stats.status.overall.pass}/${stats.status.overall.warn}/${stats.status.overall.fail}`
                : undefined,
            },
            {
              label: 'DB Warn/Fail:',
              value: stats?.status?.database
                ? `${stats.status.database.warn}/${stats.status.database.fail}`
                : undefined,
            },
            {
              label: 'WS Warn/Fail:',
              value: stats?.status?.websocket
                ? `${stats.status.websocket.warn}/${stats.status.websocket.fail}`
                : undefined,
            },
            {
              label: 'Threads Warn/Fail:',
              value: stats?.status?.threads
                ? `${stats.status.threads.warn}/${stats.status.threads.fail}`
                : undefined,
            },
          ])}
        </Panel>
      </div>
    </div>
  )
}

/** The last 20 samples, newest first: a table from 1024 up, rows below. */
function RecentMetricsPanel({
  read,
  listRows,
}: {
  read: HealthRead<HistoricalMetric[]>
  listRows: boolean
}) {
  const loading = notReadYet(read)
  const recentMetrics = (read.data ?? NO_HISTORY).slice(-20).reverse()
  return (
    <Panel
      title="Recent Metrics"
      description="Last 20 samples from the monitoring system"
      className="border-r-0"
    >
      <NotRefreshed read={read} what="these samples" />
      {!loading && read.data === null ? null : listRows && loading ? (
        <SkeletonListRows rows={6} />
      ) : listRows ? (
        <ul className="text-xs leading-4">
          {recentMetrics.map((metric, idx) => (
            // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- no field is unique (sample times are stored to the second and the row id is not sent), and the row holds no state, so a shifted position only redraws text
            <ListRow key={idx}>
              <div className="flex items-center justify-between gap-3">
                <span className="font-mono text-sm leading-5 font-medium text-foreground">
                  {formatIstTime(metric.timestamp)}
                </span>
                <Badge variant={STATUS_TAG[metric.overall_status]}>{metric.overall_status}</Badge>
              </div>
              <div className="flex flex-wrap gap-x-4 gap-y-1">
                <RowField label="FDs">{metric.fd_count}</RowField>
                <RowField label="Memory (MB)">{metric.memory_rss_mb.toFixed(1)}</RowField>
                <RowField label="DB Conns">{metric.db_connections}</RowField>
                <RowField label="WS Conns">{metric.ws_connections}</RowField>
                <RowField label="Threads">{metric.threads}</RowField>
              </div>
            </ListRow>
          ))}
        </ul>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className={HEAD}>Time</TableHead>
              <TableHead className={cn(HEAD, 'text-right')}>FDs</TableHead>
              <TableHead className={cn(HEAD, 'text-right')}>Memory (MB)</TableHead>
              <TableHead className={cn(HEAD, 'text-right')}>DB Conns</TableHead>
              <TableHead className={cn(HEAD, 'text-right')}>WS Conns</TableHead>
              <TableHead className={cn(HEAD, 'text-right')}>Threads</TableHead>
              <TableHead className={HEAD}>Status</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {loading
              ? Array.from({ length: 6 }, (_, row) => (
                  // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- placeholder rows with no data of their own
                  <TableRow key={row}>
                    {Array.from({ length: 7 }, (_, cell) => (
                      // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- placeholder cells with no data of their own
                      <TableCell key={cell} className={CELL}>
                        <Skeleton className={cn('h-3 w-14', cell > 0 && cell < 6 && 'ml-auto')} />
                      </TableCell>
                    ))}
                  </TableRow>
                ))
              : recentMetrics.map((metric, idx) => (
                  // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- no field is unique (sample times are stored to the second and the row id is not sent), and the row holds no state, so a shifted position only redraws text
                  <TableRow key={idx}>
                    <TableCell className={cn(CELL, 'font-mono')}>
                      {formatIstTime(metric.timestamp)}
                    </TableCell>
                    <TableCell className={cn(CELL, 'text-right font-mono')}>
                      {metric.fd_count}
                    </TableCell>
                    <TableCell className={cn(CELL, 'text-right font-mono')}>
                      {metric.memory_rss_mb.toFixed(1)}
                    </TableCell>
                    <TableCell className={cn(CELL, 'text-right font-mono')}>
                      {metric.db_connections}
                    </TableCell>
                    <TableCell className={cn(CELL, 'text-right font-mono')}>
                      {metric.ws_connections}
                    </TableCell>
                    <TableCell className={cn(CELL, 'text-right font-mono')}>
                      {metric.threads}
                    </TableCell>
                    <TableCell className={cn(CELL, 'py-1')}>
                      <Badge variant={STATUS_TAG[metric.overall_status]}>
                        {metric.overall_status}
                      </Badge>
                    </TableCell>
                  </TableRow>
                ))}
          </TableBody>
        </Table>
      )}
    </Panel>
  )
}
