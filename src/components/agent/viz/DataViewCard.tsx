/**
 * A `data_view` frame: the view `show_data` chose for a stored tool result.
 *
 * The web draws it with the dashboard library and offers the stored rows
 * beside the chart. The desktop does not have that library yet, so this card
 * shows the rows for every view, and says so where a chart was chosen. The
 * notes and the source line under it are the web's.
 */

import type { ReactNode } from 'react'
import {
  type Cell,
  type ChosenView,
  columnFormatter,
  type DataColumn,
  type DataTable,
  readDataView,
} from '@/lib/agent/dataView'
import { formatDateTimeIst } from '@/lib/trading/format'
import { cn } from '@/lib/utils'
import { Unreadable } from './live'
import { orMissing, Td, Th } from './snapshot/parts'

export interface DataViewCardProps {
  spec: unknown
  title?: string
  source?: string
  className?: string
}

export function DataViewCard({ spec, title, source, className }: DataViewCardProps) {
  const view = readDataView(spec)
  if (!view) return <Unreadable label={title || 'Data view'} what="data view" />
  const heading = title || 'Data'
  return (
    <figure className={cn('my-3 min-w-0', className)} aria-label={heading}>
      <StoredTables table={view.table} heading={heading} />
      <ViewNotes view={view} />
      <Under>{source ? `Snapshot. Source: ${source}` : 'Snapshot'}</Under>
    </figure>
  )
}

/** The stored rows, a table per result when results have columns of their own. */
function StoredTables({ table, heading }: { table: DataTable; heading: string }) {
  const tables = table.parts.length > 0 ? table.parts : [table]
  return (
    <div className="rounded-2xl border border-border bg-card py-3">
      <p className="px-3 pb-2 text-sm font-medium text-foreground">{heading}</p>
      {tables.map((part) => (
        <StoredRows
          key={part.name ?? part.columns.map((column) => column.key).join(',')}
          table={part}
        />
      ))}
    </div>
  )
}

function StoredRows({ table }: { table: DataTable }) {
  const formats = table.columns.map((column, index) =>
    column.kind === 'number'
      ? columnFormatter(
          column,
          table.rows.map((row) => row[index])
        )
      : null
  )
  return (
    <div className="max-h-96 overflow-auto px-3">
      <table className="w-full border-collapse">
        <caption className="pb-1 text-left text-xs font-medium text-muted-foreground">
          {table.name ?? 'The rows the tool read'}
        </caption>
        <thead>
          <tr>
            {table.columns.map((column) => (
              <Th key={column.key} numeric={column.kind === 'number'}>
                {column.currency ? `${column.label} (${column.currency})` : column.label}
              </Th>
            ))}
          </tr>
        </thead>
        <tbody>
          {table.rows.map((row, place) => (
            <tr key={`row-${place}`} className="border-t border-border">
              {row.map((cell, index) => {
                const column = table.columns[index]
                return (
                  <Td key={column.key} numeric={column.kind === 'number'}>
                    {orMissing(cellText(cell, column, formats[index]), 'Not in what the tool read')}
                  </Td>
                )
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** Above it an epoch is in milliseconds, as the server reads it. */
const MOST_SECONDS = 1e12

/** A cell as it is shown; undefined when the read has no value there. */
function cellText(
  cell: Cell,
  column: DataColumn,
  format: ((value: number) => string) | null
): string | undefined {
  if (cell === null || cell === '') return undefined
  if (typeof cell !== 'number') return String(cell)
  if (column.kind === 'time') {
    return formatDateTimeIst(cell > MOST_SECONDS ? cell : cell * 1000)
  }
  return format ? format(cell) : String(cell)
}

/** A line under the card. */
function Under({ children }: { children: ReactNode }) {
  return <p className="mt-1.5 px-1 text-[11px] text-muted-foreground">{children}</p>
}

/** The lines under a view: that its chart is not drawn, why it is a table, what it left out. */
function ViewNotes({ view }: { view: ChosenView }) {
  return (
    <>
      {view.chart && <Under>This version shows the rows, not the chart.</Under>}
      {view.reason && <Under>Shown as a table: {view.reason}</Under>}
      {leftOut(view.table, view.reason).map((note) => (
        <Under key={note}>{note}</Under>
      ))}
    </>
  )
}

/**
 * What a table's read left out, a line each, but not what `reason` already says.
 * Results with columns of their own are a table each, so each says it under its name.
 */
function leftOut(table: DataTable, reason: string | null): string[] {
  if (table.parts.length > 0) {
    return table.parts.flatMap((part) =>
      leftOut(part, null).map((note) => `${part.name ?? 'A result'}: ${note}`)
    )
  }
  const notes: string[] = []
  if (table.cut && !reason?.includes(table.cut)) notes.push(sentence(table.cut))
  if (table.hidden) notes.push(sentence(table.hidden))
  if (table.dropped > 0) {
    const rows = table.dropped === 1 ? 'row was' : 'rows were'
    notes.push(`${table.dropped} more ${rows} read than this view holds.`)
  }
  return notes
}

/** A phrase from the server as a sentence: capital first, full stop last. */
function sentence(phrase: string): string {
  return `${phrase.charAt(0).toUpperCase()}${phrase.slice(1)}.`
}
