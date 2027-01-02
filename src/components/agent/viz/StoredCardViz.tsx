/**
 * Desktop: a card `render_ui` drew in 1.0.4 to 1.0.16, drawn in this version.
 *
 * Those versions used OpenUI's chat library, which this one no longer ships.
 * The markup is the same language, so the same parser reads it; each of the 22
 * components it could hold (`storedCards.ts`) is drawn here with the app's own
 * parts, its charts with the dashboard library the other cards use.
 *
 * - **Nothing a card says is lost.** A part this version cannot draw shows its
 *   words and figures as text under a sentence, and so does a whole card that
 *   does not read or fails while it is drawn: never an empty box, never an
 *   error.
 * - **Figures are as written.** A model typed every figure in such a card, so
 *   the card says so, and one it left out is shown as missing, not as zero.
 * - **Text stays text.** HTML is shown as its characters, a link as its words
 *   and an image not at all; nothing in a card can be pressed but a section's
 *   heading.
 */

import {
  type ComponentRenderProps,
  createLibrary,
  createParser,
  defineComponent,
  type Library,
  Renderer,
} from '@openuidev/react-lang'
import { Component, type FC, lazy, type ReactNode, Suspense, useId, useMemo, useState } from 'react'
import Markdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { z } from 'zod/v4'
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
} from '@/components/ui/accordion'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { ScrollBox } from '@/components/ui/scroll-box'
import {
  callIn,
  canPlot,
  partsIn,
  STORED_COMPONENTS,
  type StoredChart,
  type StoredChartKind,
  type StoredComponent,
  saidIn,
  saysFigures,
  statementsOf,
  storedChart,
  storedChartMarkup,
  storedPrograms,
} from '@/lib/agent/storedCards'
import { cn } from '@/lib/utils'
import { CardSkeleton, RowsBoundary } from './chartFrame'
import { orMissing, Td, Th } from './snapshot/parts'

const DashboardChart = lazy(async () => ({
  default: (await import('./DashboardChart')).DashboardChart,
}))

type Props = Record<string, unknown>
type Draw = FC<ComponentRenderProps<Props>>

function words(value: unknown): string {
  return typeof value === 'string' || typeof value === 'number' ? String(value) : ''
}

function items(value: unknown): unknown[] {
  return Array.isArray(value) ? value : []
}

const MARKDOWN: Components = {
  img: () => null,
  a: ({ children }) => <>{children}</>,
}

const PROSE = cn(
  'text-sm leading-relaxed break-words text-foreground',
  '[&>*:first-child]:mt-0 [&>*:last-child]:mb-0 [&_p]:my-2 [&_strong]:font-semibold',
  '[&_ul]:my-2 [&_ul]:list-disc [&_ul]:pl-5 [&_ol]:my-2 [&_ol]:list-decimal [&_ol]:pl-5',
  '[&_:is(h1,h2,h3,h4,h5,h6)]:mt-3 [&_:is(h1,h2,h3,h4,h5,h6)]:mb-1 [&_:is(h1,h2,h3,h4,h5,h6)]:font-semibold',
  '[&_code]:rounded [&_code]:bg-muted [&_code]:px-1 [&_code]:font-mono [&_code]:text-xs',
  '[&_:is(th,td)]:border-b [&_:is(th,td)]:border-border [&_:is(th,td)]:px-2 [&_:is(th,td)]:py-1 [&_th]:text-left'
)

function Prose({ text, className }: { text: string; className?: string }) {
  if (!text) return null
  return (
    <div className={cn(PROSE, className)}>
      <Markdown remarkPlugins={[remarkGfm]} components={MARKDOWN}>
        {text}
      </Markdown>
    </div>
  )
}

const TEXT_SIZES: Record<string, string> = {
  small: 'text-xs',
  'small-heavy': 'text-xs font-semibold',
  large: 'text-base',
  'large-heavy': 'text-base font-semibold',
}

const MARKDOWN_FRAMES: Record<string, string> = {
  card: 'rounded-lg border border-border p-3',
  sunk: 'rounded-lg bg-muted p-3',
}

const ALERTS = {
  info: 'info',
  warning: 'warning',
  error: 'destructive',
  danger: 'destructive',
  success: 'profit',
} as const

/** Both callouts: a banner whose title and words carry the message, its colour only repeating it. */
const Callout: Draw = ({ props }) => (
  <Alert role="note" variant={ALERTS[words(props.variant) as keyof typeof ALERTS] ?? 'default'}>
    {words(props.title) && <p className="font-medium">{words(props.title)}</p>}
    <Prose text={words(props.description)} />
  </Alert>
)

/** A table's cell as it was written: an object as its JSON, nothing as missing. */
function cellOf(value: unknown): string | undefined {
  if (value === null || value === undefined || value === '') return undefined
  return typeof value === 'object' ? JSON.stringify(value) : String(value)
}

interface Column {
  label: string
  cells: unknown[]
  numeric: boolean
}

function Rows({ columns, label }: { columns: Column[]; label: string }) {
  const count = Math.max(0, ...columns.map((column) => column.cells.length))
  return (
    <ScrollBox className="max-h-96 overflow-auto" aria-label={label}>
      <table className="w-full border-collapse text-xs">
        <thead>
          <tr>
            {columns.map((column, place) => (
              <Th key={`${place}-${column.label}`} numeric={column.numeric}>
                {column.label}
              </Th>
            ))}
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: count }, (_, row) => (
            <tr key={`row-${row}`} className="border-t border-border">
              {columns.map((column, place) => (
                <Td key={`${place}-${column.label}`} numeric={column.numeric}>
                  {orMissing(cellOf(column.cells[row]), 'The card gives no value here')}
                </Td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </ScrollBox>
  )
}

const Table: Draw = ({ props }) => {
  const columns = partsIn(props.columns, 'Col').map((column) => {
    const cells = items(column.data)
    return {
      label: words(column.label),
      cells,
      numeric: column.type === 'number' || cells.some((cell) => typeof cell === 'number'),
    }
  })
  return columns.length > 0 ? <Rows columns={columns} label="Table" /> : null
}

function chartColumns(chart: StoredChart): Column[] {
  return [
    { label: 'Name', cells: chart.labels, numeric: false },
    ...chart.series.map((line) => ({
      label: line.name || 'Value',
      cells: line.values,
      numeric: true,
    })),
  ]
}

/** A chart, and its figures as a table for a reader who cannot see it or when it cannot be drawn. */
function Chart({ chart, caption }: { chart: StoredChart; caption: string }) {
  const [failed, setFailed] = useState(false)
  const rows = <Rows columns={chartColumns(chart)} label={caption || 'The figures of the chart'} />
  const instead = (
    <>
      <Said>This chart could not be drawn, so its figures are shown.</Said>
      {rows}
    </>
  )
  if (failed || !canPlot(chart)) return instead
  return (
    <div>
      <RowsBoundary rows={instead}>
        <Suspense fallback={<CardSkeleton />}>
          <DashboardChart markup={storedChartMarkup(chart)} onError={() => setFailed(true)} />
        </Suspense>
        {caption && <p className="mt-1 text-xs text-muted-foreground">{caption}</p>}
        <div className="sr-only">{rows}</div>
      </RowsBoundary>
    </div>
  )
}

function chartOf(kind: StoredChartKind): Draw {
  return ({ props }) => {
    const chart = storedChart(kind, props)
    const axes = [words(props.yLabel), words(props.xLabel)].filter(Boolean)
    return <Chart chart={chart} caption={axes.join(' by ')} />
  }
}

const Tag: Draw = ({ props }) => {
  const look = words(props.variant)
  const variant = look === 'danger' ? 'loss' : look === 'success' ? 'profit' : look
  return (
    <Badge variant={variant === 'info' || variant === 'warning' ? variant : 'outline'}>
      {words(props.text)}
    </Badge>
  )
}

const TagBlock: Draw = ({ props, renderNode }) => (
  <div className="flex flex-wrap gap-1.5">
    {items(props.tags).map((tag, place) =>
      tag && typeof tag === 'object' ? (
        <span key={`tag-${place}`}>{renderNode(tag)}</span>
      ) : (
        <Badge key={`tag-${place}`} variant="outline">
          {words(tag)}
        </Badge>
      )
    )}
  </div>
)

const ListBlock: Draw = ({ props }) => (
  <ol className="list-decimal space-y-2 pl-5 text-sm">
    {partsIn(props.items, 'ListItem').map((item, place) => (
      <li key={`item-${place}`}>
        <span className="font-medium">{words(item.title)}</span>
        {words(item.subtitle) && (
          <span className="block text-muted-foreground">{words(item.subtitle)}</span>
        )}
      </li>
    ))}
  </ol>
)

const SectionBlock: Draw = ({ props, renderNode }) => {
  const base = useId()
  const sections = partsIn(props.sections, 'SectionItem').map((section, place) => ({
    id: `${base}-${place}`,
    name: words(section.trigger) || words(section.value) || `Section ${place + 1}`,
    content: section.content,
  }))
  if (props.isFoldable === false) {
    return (
      <div className="space-y-4">
        {sections.map((section) => (
          <section key={section.id} className="space-y-2">
            <p className="text-sm font-medium">{section.name}</p>
            {renderNode(section.content)}
          </section>
        ))}
      </div>
    )
  }
  return (
    <Accordion type="multiple" defaultValue={sections.slice(0, 1).map((section) => section.id)}>
      {sections.map((section) => (
        <AccordionItem key={section.id} value={section.id}>
          <AccordionTrigger>{section.name}</AccordionTrigger>
          <AccordionContent className="space-y-3 text-foreground">
            {renderNode(section.content)}
          </AccordionContent>
        </AccordionItem>
      ))}
    </Accordion>
  )
}

/** A part that only ever stands inside another, which reads it. */
const inside: Draw = () => null

const DRAWN: Record<StoredComponent, Draw> = {
  Card: ({ props, renderNode }) => <>{renderNode(props.children)}</>,
  CardHeader: ({ props }) => (
    <div>
      {words(props.title) && <p className="text-base font-semibold">{words(props.title)}</p>}
      {words(props.subtitle) && (
        <p className="text-sm text-muted-foreground">{words(props.subtitle)}</p>
      )}
    </div>
  ),
  TextContent: ({ props }) => (
    <Prose text={words(props.text)} className={TEXT_SIZES[words(props.size)]} />
  ),
  MarkDownRenderer: ({ props }) => (
    <Prose text={words(props.textMarkdown)} className={MARKDOWN_FRAMES[words(props.variant)]} />
  ),
  Callout,
  TextCallout: Callout,
  Separator: () => <hr className="border-border" />,
  Table,
  Col: inside,
  BarChart: chartOf('BarChart'),
  LineChart: chartOf('LineChart'),
  AreaChart: chartOf('AreaChart'),
  HorizontalBarChart: chartOf('HorizontalBarChart'),
  Series: inside,
  PieChart: chartOf('PieChart'),
  Slice: inside,
  TagBlock,
  Tag,
  ListBlock,
  ListItem: inside,
  SectionBlock,
  SectionItem: inside,
}

const PART_ONLY: ReadonlySet<string> = new Set(
  Object.keys(DRAWN).filter((name) => DRAWN[name as StoredComponent] === inside)
)

/** The 22 components by name, each argument taken as it comes: a card stored is not refused. */
const storedLibrary: Library = createLibrary({
  root: 'Card',
  components: Object.entries(STORED_COMPONENTS).map(([name, args]) =>
    defineComponent({
      name,
      description: name,
      props: z.object(Object.fromEntries(args.map((arg) => [arg, z.any().optional()]))),
      component: DRAWN[name as StoredComponent],
    })
  ),
})

const parser = createParser(storedLibrary.toJSONSchema(), 'Card')

function Said({ children }: { children: ReactNode }) {
  return <p className="text-xs text-muted-foreground">{children}</p>
}

/** What a card or a part of it says, line by line, under the reason it is text. */
function AsText({ why, source }: { why: string; source: string }) {
  const said = saidIn(source)
  if (said.length === 0) return <Said>{why.replace(/, so .*$/, '.')}</Said>
  return (
    <div className="space-y-1">
      <Said>{why}</Said>
      <ul className="space-y-0.5 text-sm break-words whitespace-pre-wrap text-foreground">
        {said.map((text, place) => (
          <li key={`${place}-${text.slice(0, 20)}`}>{text}</li>
        ))}
      </ul>
    </div>
  )
}

const CARD_AS_TEXT = 'This card could not be drawn, so what it says is shown as text.'
const PART_AS_TEXT = 'A part of this card could not be drawn, so what it says is shown as text.'

class CardBoundary extends Component<
  { program: string; children: ReactNode },
  { failed: boolean }
> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  componentDidCatch(error: unknown) {
    console.error('[agent viz] stored card', error)
  }

  render() {
    if (!this.state.failed) return this.props.children
    return <AsText why={CARD_AS_TEXT} source={this.props.program} />
  }
}

/** The parts the parser left out, as they are written. */
function leftOut(program: string, parsed: ReturnType<typeof parser.parse>): string[] {
  const statements = statementsOf(program)
  return (parsed.meta.errors ?? [])
    .filter((error) => error.code !== 'excess-args')
    .map((error) => callIn(statements.get(error.statementId ?? '') ?? program, error.component))
}

function StoredCard({ program }: { program: string }) {
  const { drawn, missing } = useMemo(() => {
    const parsed = parser.parse(program)
    const root = parsed.root
    const empty =
      !root ||
      PART_ONLY.has(root.typeName) ||
      (root.typeName === 'Card' && items(root.props.children).length === 0)
    return { drawn: !empty, missing: empty ? [] : leftOut(program, parsed) }
  }, [program])
  if (!drawn) return <AsText why={CARD_AS_TEXT} source={program} />
  return (
    <>
      <Renderer response={program} library={storedLibrary} onError={() => undefined} />
      {missing.map((source, place) => (
        <AsText key={`${place}-${source.slice(0, 20)}`} why={PART_AS_TEXT} source={source} />
      ))}
    </>
  )
}

export function StoredCardViz({ markup, className }: { markup: string; className?: string }) {
  const programs = useMemo(() => storedPrograms(markup), [markup])
  const figures = useMemo(() => saysFigures(markup), [markup])
  return (
    <div className={cn('my-3 min-w-0 space-y-3', className)}>
      {programs.map((program, place) => (
        <div
          key={`${place}-${program.slice(0, 20)}`}
          className="space-y-3 rounded-2xl border border-border bg-card p-4"
          data-stored-card=""
        >
          <CardBoundary key={program} program={program}>
            <StoredCard program={program} />
          </CardBoundary>
        </div>
      ))}
      {figures && <Said>Numbers typed by the assistant</Said>}
    </div>
  )
}
