import type { CurrentMetrics } from '@/api/health'
import { HEAD, Missing } from '@/components/log-pages/parts'
import { CardContent } from '@/components/ui/card'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { cn } from '@/lib/utils'
import { CELL, ListRow, Panel, PanelSkeleton, RowField } from './HealthParts'
import { NotRefreshed } from './NotRefreshed'
import { type HealthRead, notReadYet } from './useHealthReads'

/**
 * Top processes and the thread snapshot: tables from 1024 up, rows below, as
 * the web's `HealthMonitor.tsx` draws them. Desktop: the processes are
 * OpenAlgo's own, and a read that failed says so instead of an empty list.
 */
export function HostPanels({
  read,
  listRows,
}: {
  read: HealthRead<CurrentMetrics>
  listRows: boolean
}) {
  const loading = notReadYet(read)
  const currentMetrics = read.data
  return (
    <div className="overflow-hidden">
      <div className="-mr-px grid xl:grid-cols-2">
        <Panel
          title="Top Memory Processes"
          description="Memory used by OpenAlgo's own process, not the rest of the computer"
        >
          <NotRefreshed read={read} what="this list" />
          {loading ? (
            <PanelSkeleton listRows={listRows} rows={5} />
          ) : currentMetrics?.processes && currentMetrics.processes.length > 0 ? (
            listRows ? (
              <ul className="text-xs leading-4">
                {currentMetrics.processes.map((proc) => (
                  <ListRow key={`${proc.pid}-${proc.name}`}>
                    <div className="flex items-baseline justify-between gap-3">
                      <span className="min-w-0 truncate text-sm leading-5 font-medium text-foreground">
                        {proc.name}
                      </span>
                      <RowField label="Mem %">{proc.memory_percent.toFixed(2)}</RowField>
                    </div>
                    <div className="flex flex-wrap gap-x-4 gap-y-1">
                      <RowField label="PID">{proc.pid ?? <Missing />}</RowField>
                      <RowField label="RSS (MB)">{proc.rss_mb.toFixed(1)}</RowField>
                      <RowField label="VMS (MB)">{proc.vms_mb.toFixed(1)}</RowField>
                    </div>
                  </ListRow>
                ))}
              </ul>
            ) : (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead className={HEAD}>Process</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>PID</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>RSS (MB)</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>VMS (MB)</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>Mem %</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {currentMetrics.processes.map((proc) => (
                    <TableRow key={`${proc.pid}-${proc.name}`}>
                      <TableCell className={CELL}>{proc.name}</TableCell>
                      <TableCell className={cn(CELL, 'text-right font-mono')}>
                        {proc.pid ?? <Missing />}
                      </TableCell>
                      <TableCell className={cn(CELL, 'text-right font-mono')}>
                        {proc.rss_mb.toFixed(1)}
                      </TableCell>
                      <TableCell className={cn(CELL, 'text-right font-mono')}>
                        {proc.vms_mb.toFixed(1)}
                      </TableCell>
                      <TableCell className={cn(CELL, 'text-right font-mono')}>
                        {proc.memory_percent.toFixed(2)}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )
          ) : currentMetrics ? (
            <CardContent className="text-sm leading-5 text-text-2">
              No process data available.
            </CardContent>
          ) : null}
        </Panel>

        <Panel title="Thread Details" description="Recent thread snapshot from the application">
          <NotRefreshed read={read} what="this list" />
          {loading ? (
            <PanelSkeleton listRows={listRows} rows={5} />
          ) : currentMetrics?.threads.details && currentMetrics.threads.details.length > 0 ? (
            listRows ? (
              <ul className="text-xs leading-4">
                {currentMetrics.threads.details.map((thread) => (
                  <ListRow key={`${thread.id}-${thread.name}`}>
                    <div className="flex items-baseline justify-between gap-3">
                      <span className="min-w-0 truncate text-sm leading-5 font-medium text-foreground">
                        {thread.name}
                      </span>
                      <RowField label="Alive">{thread.alive ? 'Yes' : 'No'}</RowField>
                    </div>
                    <div className="flex flex-wrap gap-x-4 gap-y-1">
                      <RowField label="ID">{thread.id ?? <Missing />}</RowField>
                      <RowField label="Daemon">{thread.daemon ? 'Yes' : 'No'}</RowField>
                    </div>
                  </ListRow>
                ))}
              </ul>
            ) : (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead className={HEAD}>Thread</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>ID</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>Daemon</TableHead>
                    <TableHead className={cn(HEAD, 'text-right')}>Alive</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {currentMetrics.threads.details.map((thread) => (
                    <TableRow key={`${thread.id}-${thread.name}`}>
                      <TableCell className={CELL}>{thread.name}</TableCell>
                      <TableCell className={cn(CELL, 'text-right font-mono')}>
                        {thread.id ?? <Missing />}
                      </TableCell>
                      <TableCell className={cn(CELL, 'text-right')}>
                        {thread.daemon ? 'Yes' : 'No'}
                      </TableCell>
                      <TableCell className={cn(CELL, 'text-right')}>
                        {thread.alive ? 'Yes' : 'No'}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )
          ) : currentMetrics ? (
            <CardContent className="text-sm leading-5 text-text-2">
              No thread details available.
            </CardContent>
          ) : null}
        </Panel>
      </div>
    </div>
  )
}
