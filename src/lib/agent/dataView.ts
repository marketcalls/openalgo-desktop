/**
 * Reading a `data_view` frame.
 *
 * `show_data` chose the view on the server from a stored tool result, so the
 * spec carries the figures as they were stored: this module only checks that
 * each part is the shape its view needs, and formats the table side.
 *
 * The web's module also writes the chart for `@openuidev/dashboard-library`,
 * which the desktop does not have yet.
 */

import { asRecord, asText } from '@/components/agent/viz/spec'
import { formatIndian } from '@/lib/trading/format'

export const DATA_VIEW_VIZ = 'data_view'

export type FigureFormat = 'number' | 'count' | 'money' | 'percent'
export type Cell = string | number | boolean | null

export interface DataColumn {
  key: string
  label: string
  kind: 'text' | 'number' | 'time'
  format: FigureFormat
  /** The three-letter currency of a money column; none when the read does not say. */
  currency?: string | null
}

export interface DataTable {
  columns: DataColumn[]
  rows: Cell[][]
  /** Rows the result held that the view does not carry. */
  dropped: number
  /** What the read itself left out, in words, when its answer says it left rows out. */
  cut: string | null
  /** The columns past the reader's cap that are not shown, in words. */
  hidden: string | null
  /** The result a part's rows came from, for one of several results' own tables. */
  name: string | null
  /** One table per source, when the sources do not share their columns. */
  parts: DataTable[]
}

interface Labelled {
  labels: string[]
  format: FigureFormat
  /** The three-letter currency of money figures; none when the read does not say. */
  currency?: string | null
}

export interface Bars extends Labelled {
  view: 'rank_bars' | 'diverging_bars' | 'bars'
  values: number[]
  valueLabel: string
  /** For a ranking: the top N its Leaderboard keeps of every row it is given. */
  limit?: number | null
}

/** How the library's TimeSeries draws a figure over time. */
export type TimeMark = 'line' | 'area' | 'bar'

export interface Donut extends Labelled {
  view: 'donut'
  values: number[]
  total: number
  valueLabel: string
}

export interface Series {
  name: string
  values: (number | null)[]
}

export interface Stacked extends Labelled {
  view: 'stacked_bars'
  series: Series[]
  type?: TimeMark
  /** `percent` stacks each part's share of the whole. */
  stacked?: true | 'percent'
  /** The label of a last period still in progress, drawn dashed. */
  forecastFrom?: string | null
  /** How an area runs between points; the library's smoothed curve when omitted. */
  curve?: 'linear'
}

export interface Lines extends Labelled {
  view: 'lines'
  series: Series[]
  /** Several instruments' lines, each indexed to 100 at the first shared time. */
  rebased: boolean
  /** The time the lines are indexed to 100 at, when they are. */
  indexedAt: string | null
  type?: TimeMark
  /** The label of a last period still in progress, drawn dashed. */
  forecastFrom?: string | null
}

export interface SmallMultiples extends Labelled {
  view: 'small_multiples'
  series: Series[]
  type?: 'line' | 'area'
}

export interface Dumbbell extends Labelled {
  view: 'dumbbell'
  before: number[]
  after: number[]
  beforeLabel: string
  afterLabel: string
}

export interface Meter {
  view: 'meter'
  value: number
  low: number
  high: number
  valueLabel: string
  lowLabel: string
  highLabel: string
  format: FigureFormat
  currency?: string | null
}

export interface Compare {
  view: 'compare'
  labels: string[]
  metrics: {
    key: string
    label: string
    format: FigureFormat
    currency?: string | null
    values: (number | null)[]
  }[]
}

export interface Hero {
  view: 'hero'
  value: number
  valueLabel: string
  format: FigureFormat
  currency?: string | null
}

export type DataChart =
  | Bars
  | Donut
  | Stacked
  | Lines
  | SmallMultiples
  | Dumbbell
  | Meter
  | Compare
  | Hero

export interface DataSource {
  label: string
  tool: string
  name: string
}

export interface ChosenView {
  /** The view drawn: a chart's, or `table`. */
  view: string
  /** The shape the model asked for. */
  asked: string
  /** Why the result is a table instead, when it is one. */
  reason: string | null
  chart: DataChart | null
  /** What the reader should know about the chart, a line each. */
  notes: string[]
  table: DataTable
  sources: DataSource[]
}

const FORMATS: readonly FigureFormat[] = ['number', 'count', 'money', 'percent']
const KINDS: readonly DataColumn['kind'][] = ['text', 'number', 'time']

function format(value: unknown): FigureFormat {
  return FORMATS.includes(value as FigureFormat) ? (value as FigureFormat) : 'number'
}

function strings(value: unknown): string[] | null {
  if (!Array.isArray(value)) return null
  return value.every((item) => typeof item === 'string') ? (value as string[]) : null
}

function numbers(value: unknown, length?: number): number[] | null {
  if (!Array.isArray(value)) return null
  if (length !== undefined && value.length !== length) return null
  return value.every((item) => typeof item === 'number' && Number.isFinite(item))
    ? (value as number[])
    : null
}

function gappy(value: unknown, length: number): (number | null)[] | null {
  if (!Array.isArray(value) || value.length !== length) return null
  return value.every((item) => item === null || (typeof item === 'number' && Number.isFinite(item)))
    ? (value as (number | null)[])
    : null
}

function finite(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

function text(value: unknown, fallback = ''): string {
  return asText(value) ?? fallback
}

const CURRENCY_CODE = /^[A-Z]{3}$/

function currencyCode(value: unknown): string | null {
  return typeof value === 'string' && CURRENCY_CODE.test(value) ? value : null
}

function count(value: unknown): number | null {
  return typeof value === 'number' && Number.isInteger(value) && value > 0 ? value : null
}

function timeMark(value: unknown): TimeMark | undefined {
  return value === 'line' || value === 'area' || value === 'bar' ? value : undefined
}

function series(value: unknown, length: number): Series[] | null {
  if (!Array.isArray(value) || value.length === 0) return null
  const read: Series[] = []
  for (const item of value) {
    const record = asRecord(item)
    const values = gappy(record?.values, length)
    if (!record || !values) return null
    read.push({ name: text(record.name, 'Series'), values })
  }
  return read
}

function readChart(view: string, value: unknown): DataChart | null {
  const chart = asRecord(value)
  if (!chart) return null
  const labels = strings(chart.labels)
  const shown = format(chart.format)
  const currency = currencyCode(chart.currency)
  switch (view) {
    case 'rank_bars':
    case 'diverging_bars':
    case 'bars': {
      const values = labels && numbers(chart.values, labels.length)
      if (!labels || !values || labels.length === 0) return null
      return {
        view,
        labels,
        values,
        valueLabel: text(chart.value_label),
        format: shown,
        currency,
        limit: view === 'rank_bars' ? count(chart.limit) : null,
      }
    }
    case 'donut': {
      const values = labels && numbers(chart.values, labels.length)
      const total = finite(chart.total)
      if (!labels || !values || total === null || labels.length === 0) return null
      const valueLabel = text(chart.value_label)
      return { view, labels, values, total, valueLabel, format: shown, currency }
    }
    case 'stacked_bars':
    case 'lines':
    case 'small_multiples': {
      const lines = labels && series(chart.series, labels.length)
      if (!labels || !lines || labels.length < 2) return null
      const type = timeMark(chart.type)
      if (view === 'small_multiples') {
        const panel = type === 'line' ? 'line' : 'area'
        return { view, labels, series: lines, format: shown, currency, type: panel }
      }
      const forecast = asText(chart.forecast_from)
      const forecastFrom = forecast !== null && labels.includes(forecast) ? forecast : null
      if (view === 'stacked_bars') {
        const stacked = chart.stacked === 'percent' ? 'percent' : true
        return { view, labels, series: lines, format: shown, currency, type, stacked, forecastFrom }
      }
      const rebased = chart.rebased === true
      const indexedAt = rebased ? asText(chart.indexed_at) : null
      return {
        view,
        labels,
        series: lines,
        rebased,
        indexedAt,
        format: shown,
        currency,
        type,
        forecastFrom,
      }
    }
    case 'dumbbell': {
      const before = labels && numbers(chart.before, labels.length)
      const after = labels && numbers(chart.after, labels.length)
      if (!labels || !before || !after || labels.length === 0) return null
      return {
        view,
        labels,
        before,
        after,
        beforeLabel: text(chart.before_label, 'Before'),
        afterLabel: text(chart.after_label, 'After'),
        format: shown,
        currency,
      }
    }
    case 'meter': {
      const [reading, low, high] = [finite(chart.value), finite(chart.low), finite(chart.high)]
      if (reading === null || low === null || high === null || !(low <= reading && reading <= high))
        return null
      return {
        view,
        value: reading,
        low,
        high,
        valueLabel: text(chart.value_label, 'Value'),
        lowLabel: text(chart.low_label, 'Low'),
        highLabel: text(chart.high_label, 'High'),
        format: shown,
        currency,
      }
    }
    case 'compare': {
      if (!labels || labels.length < 2 || !Array.isArray(chart.metrics)) return null
      const metrics: Compare['metrics'] = []
      for (const item of chart.metrics) {
        const metric = asRecord(item)
        const values = gappy(metric?.values, labels.length)
        if (!metric || !values) return null
        metrics.push({
          key: text(metric.key),
          label: text(metric.label, text(metric.key)),
          format: format(metric.format),
          currency: currencyCode(metric.currency),
          values,
        })
      }
      return metrics.length > 0 ? { view, labels, metrics } : null
    }
    case 'hero': {
      const reading = finite(chart.value)
      if (reading === null) return null
      return {
        view,
        value: reading,
        valueLabel: text(chart.value_label),
        format: shown,
        currency,
      }
    }
    default:
      return null
  }
}

function cell(value: unknown): Cell {
  if (value === null || typeof value === 'string' || typeof value === 'boolean') return value
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

function readTable(value: unknown, depth = 0): DataTable | null {
  const table = asRecord(value)
  if (!table || !Array.isArray(table.columns) || !Array.isArray(table.rows)) return null
  const columns: DataColumn[] = []
  for (const item of table.columns) {
    const column = asRecord(item)
    const key = asText(column?.key)
    if (!column || key === null) return null
    const kind = KINDS.includes(column.kind as DataColumn['kind'])
      ? (column.kind as DataColumn['kind'])
      : 'text'
    columns.push({
      key,
      label: text(column.label, key),
      kind,
      format: format(column.format),
      currency: currencyCode(column.currency),
    })
  }
  const rows: Cell[][] = []
  for (const row of table.rows) {
    if (!Array.isArray(row) || row.length !== columns.length) return null
    rows.push(row.map(cell))
  }
  const parts =
    depth === 0 && Array.isArray(table.parts)
      ? table.parts.map((part) => readTable(part, 1)).filter((part) => part !== null)
      : []
  const dropped = finite(table.dropped)
  return {
    columns,
    rows,
    dropped: dropped !== null && dropped > 0 ? dropped : 0,
    cut: asText(table.cut),
    hidden: asText(table.hidden),
    name: asText(table.name),
    parts,
  }
}

/**
 * The frame's spec as a view, or `null` when its table cannot be read.
 *
 * A chart that cannot be read leaves the view as its table, which every frame
 * carries, so a damaged chart part still shows the stored rows.
 */
export function readDataView(spec: unknown): ChosenView | null {
  const record = asRecord(spec)
  const table = readTable(record?.table)
  if (!record || !table) return null
  const asked = text(record.view, 'table')
  const chart = asked === 'table' ? null : readChart(asked, record.chart)
  const notes = chart ? (strings(asRecord(record.chart)?.notes) ?? []) : []
  const sources = Array.isArray(record.sources)
    ? record.sources
        .map(asRecord)
        .filter((source) => source !== null)
        .map((source) => ({
          label: text(source.label),
          tool: text(source.tool),
          name: text(source.name),
        }))
    : []
  return {
    view: chart ? asked : 'table',
    asked: text(record.asked, asked),
    reason: asText(record.reason),
    chart,
    notes,
    table,
    sources,
  }
}

const MAX_DECIMALS = 4

function decimalsOf(value: number): number {
  const written = String(value)
  if (written.includes('e')) return MAX_DECIMALS
  const point = written.indexOf('.')
  return point < 0 ? 0 : Math.min(written.length - point - 1, MAX_DECIMALS)
}

/**
 * How every figure of one column is written: Indian grouping, and one count of
 * decimals for the whole column, the most any of its stored values has (two
 * for a percentage, none for a count of whole things).
 */
export function columnFormatter(
  column: Pick<DataColumn, 'format'>,
  values: readonly Cell[]
): (value: number) => string {
  const figures = values.filter((value): value is number => typeof value === 'number')
  const most = figures.reduce((count, value) => Math.max(count, decimalsOf(value)), 0)
  const decimals =
    column.format === 'percent'
      ? 2
      : column.format === 'money'
        ? Math.max(2, most)
        : column.format === 'count' && most === 0
          ? 0
          : most
  const suffix = column.format === 'percent' ? '%' : ''
  return (value) => `${formatIndian(value, decimals)}${suffix}`
}
