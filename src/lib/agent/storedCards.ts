/**
 * Desktop: the cards `render_ui` stored from 1.0.4 to 1.0.16.
 *
 * Those versions drew OpenUI's chat library (`@openuidev/react-ui`) with the
 * 22 components below, rooted at `Card`. 2.0.0 draws views with the libraries
 * the web draws with, whose components of the same name take other arguments,
 * so a chat written before needs its own reading: `StoredCardViz.tsx` draws
 * each of the 22, and this module holds what that needs of the markup itself.
 *
 * `fixtures/openui-lang-1.0.md` is the reference those versions gave the
 * model, the same file in every one of them, and `storedCards.test.ts` holds
 * this list to it.
 */

import { plottable } from './chartAxes'
import { Call, type Lang, write } from './dataView'
import { figureInProse, isFigureText } from './writtenFigures'

/** Each component and its arguments, in the order the markup passes them. */
export const STORED_COMPONENTS = {
  Card: ['children'],
  CardHeader: ['title', 'subtitle'],
  TextContent: ['text', 'size'],
  MarkDownRenderer: ['textMarkdown', 'variant'],
  Callout: ['variant', 'title', 'description', 'visible'],
  TextCallout: ['variant', 'title', 'description'],
  Separator: ['orientation', 'decorative'],
  Table: ['columns'],
  Col: ['label', 'data', 'type'],
  BarChart: ['labels', 'series', 'variant', 'xLabel', 'yLabel'],
  LineChart: ['labels', 'series', 'variant', 'xLabel', 'yLabel'],
  AreaChart: ['labels', 'series', 'variant', 'xLabel', 'yLabel'],
  HorizontalBarChart: ['labels', 'series', 'variant', 'xLabel', 'yLabel'],
  Series: ['category', 'values'],
  PieChart: ['labels', 'values', 'variant', 'appearance'],
  Slice: ['category', 'value'],
  TagBlock: ['tags'],
  Tag: ['text', 'icon', 'size', 'variant'],
  ListBlock: ['items'],
  ListItem: ['title', 'subtitle'],
  SectionBlock: ['sections', 'isFoldable'],
  SectionItem: ['value', 'trigger', 'content'],
} as const satisfies Record<string, readonly string[]>

export type StoredComponent = keyof typeof STORED_COMPONENTS

/** The roots a view of 2.0.0 is written with. */
const VIEW_ROOTS = new Set(['Col', 'Dashboard'])

const ROOT = /^root\s*=(?!=)\s*(?:([A-Za-z]\w*)\s*\()?/

/** Where each `root = ` statement starts, outside strings and brackets. */
function roots(markup: string): { at: number; name: string }[] {
  const found: { at: number; name: string }[] = []
  let depth = 0
  for (let at = 0; at < markup.length; at += 1) {
    const char = markup[at]
    if (char === '"') {
      at = endOfString(markup, at)
      continue
    }
    if (char === '(' || char === '[' || char === '{') depth += 1
    else if (char === ')' || char === ']' || char === '}') depth = Math.max(0, depth - 1)
    else if (char === 'r' && depth === 0 && !/[\w$.@]/.test(markup[at - 1] ?? '')) {
      const match = ROOT.exec(markup.slice(at, at + 200))
      if (match) found.push({ at, name: match[1] ?? '' })
    }
  }
  return found
}

/** The index of the quote that closes the string opened at `from`, or the last index. */
function endOfString(markup: string, from: number): number {
  for (let at = from + 1; at < markup.length; at += 1) {
    if (markup[at] === '\\') at += 1
    else if (markup[at] === '"') return at
  }
  return markup.length - 1
}

/** Whether `markup` is a card of an earlier version rather than a view of this one. */
export function isStoredCard(markup: string): boolean {
  const first = roots(markup)[0]
  return first === undefined || !VIEW_ROOTS.has(first.name)
}

/**
 * The cards in a stored answer, each a program of its own.
 *
 * An answer that drew two cards was stored with the second program straight
 * after the first, without a line between them. What stands before the first
 * `root` belongs to the first.
 */
export function storedPrograms(markup: string): string[] {
  const starts = roots(markup).map((root) => root.at)
  if (starts.length < 2) return [markup]
  return starts.map((start, index) =>
    markup.slice(index === 0 ? 0 : start, starts[index + 1] ?? markup.length).trim()
  )
}

/** Words that set how a part looks, never something it says. */
const SETTINGS = new Set(
  (
    'small default large small-heavy large-heavy clear card sunk info warning error success ' +
    'neutral danger horizontal vertical string number action grouped stacked linear natural ' +
    'step pie donut circular semiCircular sm md lg image icon'
  ).split(' ')
)

/** A string, a number standing alone, `null`, or the comma and brackets between them. */
const LITERAL = /"(?:\\.|[^"\\])*"?|(?<![\w$.])-?\d+(?:\.\d+)?(?:e[+-]?\d+)?(?![\w.])/gi

/**
 * What a part of a card says, in the order it was written: its words and its
 * figures, without the settings of its look. For a part that cannot be drawn.
 */
export function saidIn(source: string): string[] {
  return [...source.matchAll(LITERAL)]
    .map(([literal]) => unquoted(literal).trim())
    .filter((text) => text !== '' && !SETTINGS.has(text))
}

/** Whether a card shows a figure, all of which the model typed: none of them came from a read. */
export function saysFigures(markup: string): boolean {
  return [...markup.matchAll(LITERAL)].some(([literal]) => {
    if (!literal.startsWith('"')) return true
    const text = unquoted(literal)
    return isFigureText(text) || figureInProse(text)
  })
}

function unquoted(literal: string): string {
  if (!literal.startsWith('"')) return literal
  try {
    return String(JSON.parse(literal))
  } catch {
    return literal.replace(/^"|"$/g, '')
  }
}

/** The statements of a program by name, as written. */
export function statementsOf(markup: string): Map<string, string> {
  const found = new Map<string, string>()
  let start = 0
  let depth = 0
  const keep = (end: number) => {
    const match = /^\s*(\$?[A-Za-z_]\w*)\s*=(?!=)([\s\S]*)$/.exec(markup.slice(start, end))
    if (match) found.set(match[1], match[2].trim())
    start = end + 1
  }
  for (let at = 0; at < markup.length; at += 1) {
    const char = markup[at]
    if (char === '"') at = endOfString(markup, at)
    else if ('([{'.includes(char)) depth += 1
    else if (')]}'.includes(char)) depth = Math.max(0, depth - 1)
    else if (char === '\n' && depth === 0) keep(at)
  }
  keep(markup.length)
  return found
}

/** One line of a chart: its name and a figure, or nothing, for each label. */
export interface StoredSeries {
  name: string
  values: (number | null)[]
}

export type StoredChartKind =
  | 'BarChart'
  | 'HorizontalBarChart'
  | 'LineChart'
  | 'AreaChart'
  | 'PieChart'

export interface StoredChart {
  kind: StoredChartKind
  labels: string[]
  series: StoredSeries[]
  variant: string
}

/** A stored chart had no title of its own; its card needs one a screen reader can name. */
const TITLES: Record<string, string> = {
  PieChart: 'Pie chart',
  LineChart: 'Line chart',
  AreaChart: 'Area chart',
}
const CURVES: Record<string, string> = { linear: 'linear', natural: 'smooth', step: 'step' }
const FORMAT: Lang = { type: 'number', decimals: 2 }

function whole(chart: StoredChart): boolean {
  return chart.series.every((line) =>
    line.values.every((value) => value === null || Number.isInteger(value))
  )
}

/** The chart as the dashboard library draws it: the same kind, labels and figures. */
export function storedChartMarkup(chart: StoredChart): string {
  const format = whole(chart) ? { type: 'number', decimals: 0 } : FORMAT
  const series = chart.series.map((line) => new Call('Series', [line.name, line.values]))
  const drawn = (() => {
    switch (chart.kind) {
      case 'PieChart':
        return new Call('Donut', [chart.labels, chart.series[0]?.values ?? [], format])
      case 'LineChart':
      case 'AreaChart':
        return new Call('TimeSeries', [
          chart.labels,
          series,
          chart.kind === 'LineChart' ? 'line' : 'area',
          format,
          false,
          null,
          null,
          null,
          CURVES[chart.variant] ?? 'linear',
        ])
      default:
        return new Call('Bars', [
          chart.labels,
          series,
          format,
          chart.kind === 'BarChart' ? 'vertical' : 'horizontal',
          chart.variant === 'stacked',
        ])
    }
  })()
  const card = new Call('Card', [TITLES[chart.kind] ?? 'Bar chart', [drawn], 'full'])
  return `root = ${write(new Call('Dashboard', [[new Call('Section', ['', [new Call('Row', [[card]])]])]]))}`
}

/** The call of `component` in a statement, brackets and all, or the statement itself. */
export function callIn(statement: string, component: string): string {
  const at = statement.search(new RegExp(`(?<![\\w$])${component}\\s*\\(`))
  if (at < 0) return statement
  let depth = 0
  for (let index = statement.indexOf('(', at); index < statement.length; index += 1) {
    const char = statement[index]
    if (char === '"') index = endOfString(statement, index)
    else if (char === '(') depth += 1
    else if (char === ')') {
      depth -= 1
      if (depth === 0) return statement.slice(at, index + 1)
    }
  }
  return statement.slice(at)
}

/** A figure a chart can draw, or nothing. */
function figure(value: unknown): number | null {
  const read = typeof value === 'string' && value.trim() ? Number(value) : value
  return typeof read === 'number' && plottable(read) ? read : null
}

function textOf(value: unknown): string {
  return value === null || value === undefined ? '' : String(value)
}

function list(value: unknown): unknown[] {
  return Array.isArray(value) ? value : []
}

/** The arguments of a part written inside another, such as a chart's `Series`. */
export function partsIn(value: unknown, name: StoredComponent): Record<string, unknown>[] {
  return list(value).flatMap((part) => {
    const node = part as { typeName?: unknown; props?: unknown } | null
    return node && typeof node === 'object' && node.typeName === name
      ? [(node.props ?? {}) as Record<string, unknown>]
      : []
  })
}

/** What a stored chart plots, with a figure it lacks left out rather than drawn as zero. */
export function storedChart(kind: StoredChartKind, props: Record<string, unknown>): StoredChart {
  const variant = textOf(props.variant)
  const slices = kind === 'PieChart' ? partsIn(props.labels, 'Slice') : []
  const labels =
    slices.length > 0
      ? slices.map((slice) => textOf(slice.category))
      : list(props.labels).map(textOf)
  const line = (name: string, values: unknown[]): StoredSeries => ({
    name,
    values: labels.map((_, index) => figure(values[index])),
  })
  const series =
    kind === 'PieChart'
      ? [line('', slices.length > 0 ? slices.map((slice) => slice.value) : list(props.values))]
      : partsIn(props.series, 'Series').map((one) => line(textOf(one.category), list(one.values)))
  return { kind, labels, series, variant }
}

/** Whether the library can draw the chart: it has labels and at least one figure, a pie only parts of a whole. */
export function canPlot(chart: StoredChart): boolean {
  const values = chart.series.flatMap((line) => line.values)
  if (chart.labels.length === 0 || values.every((value) => value === null)) return false
  return chart.kind !== 'PieChart' || values.every((value) => value !== null && value >= 0)
}
