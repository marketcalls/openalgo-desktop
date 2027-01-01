/**
 * The Usage page's charts, each with the rows its table view shows and the
 * colour of each series. Drawn by `UsageStack` with Plotly: the desktop does
 * not ship the web's dashboard library.
 *
 * A colour has one job on the page: each source keeps its colour in every week
 * (a source with no usage is left out, and the rest keep theirs), and the two
 * billing series have colours of their own. The palettes passed the dataviz
 * validator in light (on white) and dark (on the dark card and the analyzer
 * surface); orange takes a darker step in dark. Not recorded is a muted grey, the
 * colour of "other".
 */

import type * as PlotlyTypes from 'plotly.js'
import type { UsageDay, UsageSource, UsageWeek } from '@/api/agentUsage'
import { formatCost, formatTokens } from '@/components/agent/UsageBadge'

/** A series' colour in each look. */
export interface Mark {
  light: string
  dark: string
}

export const SOURCE_ORDER: readonly UsageSource[] = ['you', 'routine', 'chat_app', 'bot', 'unknown']

export const SOURCE_LABELS: Record<UsageSource, string> = {
  you: 'You',
  routine: 'Routines',
  chat_app: 'Chat apps',
  bot: 'Bots',
  unknown: 'Not recorded',
}

const SOURCE_MARKS: Record<UsageSource, Mark> = {
  you: { light: '#6155e8', dark: '#7b72f2' },
  routine: { light: '#16b76f', dark: '#16b76f' },
  chat_app: { light: '#ff8000', dark: '#f07800' },
  bot: { light: '#df507b', dark: '#df507b' },
  unknown: { light: '#b4b4b4', dark: 'rgba(250, 250, 250, 0.3)' },
}

export const BILLED = 'Billed per token'
export const ON_YOUR_PLAN = 'On your plan'

const BILLED_MARK: Mark = { light: '#3894ff', dark: '#3894ff' }
const PLAN_MARK: Mark = { light: '#a0522d', dark: '#b8693a' }

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'] as const

/** A day as the charts name it, such as `Mon 14`. */
export function dayLabel(day: string): string {
  const date = new Date(`${day}T00:00:00Z`)
  return `${WEEKDAYS[date.getUTCDay()]} ${date.getUTCDate()}`
}

/** A chart's figures as its table view shows them, written as the page writes them. */
export interface UsageTable {
  columns: string[]
  rows: string[][]
}

export interface UsageSeries {
  name: string
  values: number[]
  mark: Mark
}

export interface UsageChart {
  /** Stacked bars, or a stacked area drawn straight from day to day. */
  form: 'bars' | 'area'
  labels: string[]
  series: UsageSeries[]
  table: UsageTable
}

/** The sources that used anything this week, in their fixed order. */
export function usedSources(week: UsageWeek): UsageSource[] {
  return SOURCE_ORDER.filter((source) => week.days.some((day) => (day.by_source[source] ?? 0) > 0))
}

function tokensOf(day: UsageDay, source: UsageSource): number {
  return day.by_source[source] ?? 0
}

/** Each day's tokens as a bar, stacked by who started the work. */
export function sourceChart(week: UsageWeek): UsageChart {
  const sources = usedSources(week)
  const labels = week.days.map((day) => dayLabel(day.date))
  return {
    form: 'bars',
    labels,
    series: sources.map((source) => ({
      name: SOURCE_LABELS[source],
      values: week.days.map((day) => tokensOf(day, source)),
      mark: SOURCE_MARKS[source],
    })),
    table: {
      columns: ['Day', ...sources.map((source) => SOURCE_LABELS[source])],
      rows: week.days.map((day, index) => [
        labels[index],
        ...sources.map((source) => formatTokens(tokensOf(day, source))),
      ]),
    },
  }
}

/**
 * Each day's tokens as a stacked area: billed per token, and on the trader's plan.
 * Straight between days, because a smoothed curve overshoots between a busy day and a
 * quiet one, drawing the upper layer below the lower and plan usage that was
 * never spent.
 */
export function billingChart(week: UsageWeek): UsageChart {
  const labels = week.days.map((day) => dayLabel(day.date))
  return {
    form: 'area',
    labels,
    series: [
      { name: BILLED, values: week.days.map((day) => day.billed_tokens), mark: BILLED_MARK },
      { name: ON_YOUR_PLAN, values: week.days.map((day) => day.plan_tokens), mark: PLAN_MARK },
    ],
    table: {
      columns: ['Day', BILLED, ON_YOUR_PLAN, 'API spend'],
      rows: week.days.map((day, index) => [
        labels[index],
        formatTokens(day.billed_tokens),
        formatTokens(day.plan_tokens),
        formatCost(day.cost_usd),
      ]),
    },
  }
}

/** The chart as Plotly's traces, each in its colour for this look. */
export function usageTraces(usage: UsageChart, light: boolean): Partial<PlotlyTypes.PlotData>[] {
  return usage.series.map(({ name, values, mark }) => {
    const color = light ? mark.light : mark.dark
    const shared = { name, x: usage.labels, y: values, hovertemplate: '%{y:,}' }
    return usage.form === 'bars'
      ? { ...shared, type: 'bar', marker: { color } }
      : {
          ...shared,
          type: 'scatter',
          mode: 'lines',
          stackgroup: 'tokens',
          fillcolor: color,
          line: { color, width: 1, shape: 'linear' },
        }
  })
}
