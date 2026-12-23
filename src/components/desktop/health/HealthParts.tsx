import { AlertCircle, CheckCircle, WifiOff, XCircle } from 'lucide-react'
import type { ComponentProps, ReactNode } from 'react'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { cn } from '@/lib/utils'

/*
 * The Health page's own parts, as the web's `HealthMonitor.tsx` defines them.
 * They live here because the desktop's cards on that page (what was missed or
 * lost, the feed connections, unconfirmed orders) are drawn with them too.
 */

export type Status = 'pass' | 'warn' | 'fail' | 'unknown'

/**
 * A cell of the 28 px tables: 6 px above and below its 16 px line, 12 px in
 * from the panel edge, the same inset as the shared header cell.
 */
export const CELL = 'py-1.5 text-xs leading-4 first:pl-3 last:pr-3'

export const STATUS_DOT: Record<Status, string> = {
  pass: 'bg-profit',
  warn: 'bg-warning',
  fail: 'bg-loss',
  unknown: 'bg-text-3',
}

export function StatusIcon({ status }: { status: Status }) {
  if (status === 'pass') return <CheckCircle className="size-4 shrink-0 text-profit" />
  if (status === 'warn') return <AlertCircle className="size-4 shrink-0 text-warning" />
  if (status === 'fail') return <XCircle className="size-4 shrink-0 text-loss" />
  return <WifiOff className="size-4 shrink-0 text-text-3" />
}

export interface PanelProps extends Omit<ComponentProps<typeof Card>, 'title'> {
  title: ReactNode
  description?: string
  titleClassName?: string
}

/** A panel on hairlines: the title with its line beside it, then the body. */
export function Panel({
  title,
  description,
  titleClassName,
  className,
  children,
  ...props
}: PanelProps) {
  return (
    <Card
      className={cn('min-w-0 gap-0 rounded-none border-t-0 border-l-0 bg-surface', className)}
      {...props}
    >
      {/* Beside the title from 768 up; on a phone every description sits under it. */}
      <CardHeader className="flex min-h-10 flex-wrap items-baseline gap-x-3 gap-y-0.5 py-2.5 max-md:flex-col max-md:content-start max-md:items-start">
        <CardTitle className={titleClassName}>{title}</CardTitle>
        {description && (
          <CardDescription className="text-xs leading-4 text-text-3">{description}</CardDescription>
        )}
      </CardHeader>
      {children}
    </Card>
  )
}

/** A label and its figure inside a phone list row. */
export function RowField({ label, children }: { label: string; children: ReactNode }) {
  return (
    <span className="inline-flex items-baseline gap-1.5">
      <span className="text-text-3">{label}</span>
      <span className="font-mono text-foreground">{children}</span>
    </span>
  )
}

export function ListRow({ children }: { children: ReactNode }) {
  return (
    <li className="flex flex-col gap-1 border-b border-grid px-3 py-2.5 last:border-b-0">
      {children}
    </li>
  )
}

/** Placeholders in the shape the panel will take: list rows below 1024, else a table. */
export function PanelSkeleton({ listRows, rows }: { listRows: boolean; rows: number }) {
  return listRows ? <SkeletonListRows rows={rows} /> : <SkeletonRows rows={rows} />
}

/** Placeholder list rows below 1024, the height of the rows that replace them. */
export function SkeletonListRows({ rows }: { rows: number }) {
  return (
    <ul aria-hidden="true">
      {Array.from({ length: rows }, (_, row) => (
        // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- placeholder rows with no data of their own
        <ListRow key={row}>
          <div className="flex h-5 items-center">
            <Skeleton className="h-3.5 w-3/5" />
          </div>
          <div className="flex h-4 items-center">
            <Skeleton className="h-3 w-1/2" />
          </div>
        </ListRow>
      ))}
    </ul>
  )
}

/** Placeholder rows for a table that has not answered yet. */
export function SkeletonRows({ rows }: { rows: number }) {
  return (
    <div aria-hidden="true">
      <div className="h-7 border-b border-line bg-raised" />
      {Array.from({ length: rows }, (_, row) => (
        // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- placeholder rows with no data of their own
        <div
          key={row}
          className="flex h-7 items-center gap-6 border-b border-grid px-3 last:border-b-0"
        >
          <Skeleton className="h-3 w-24" />
          <Skeleton className="ml-auto h-3 w-12" />
          <Skeleton className="h-3 w-12" />
          <Skeleton className="h-3 w-12" />
        </div>
      ))}
    </div>
  )
}
