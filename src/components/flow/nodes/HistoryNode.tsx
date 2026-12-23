/**
 * History Node
 * Fetch historical OHLCV data for a symbol
 */

import { Handle, Position } from '@xyflow/react'
import { TrendingUp } from 'lucide-react'
import { memo } from 'react'
import { historyFaceInterval, historyFaceRange } from '@/lib/desktopFlow'
import { cn } from '@/lib/utils'
import type { HistoryNodeData } from '@/types/flow'

interface HistoryNodeProps {
  data: HistoryNodeData
  selected?: boolean
}

export const HistoryNode = memo(({ data, selected }: HistoryNodeProps) => {
  return (
    <div className={cn('workflow-node', selected && 'selected')}>
      <Handle type="target" position={Position.Top} className="!top-0 !-translate-y-1/2" />
      <div className="p-3">
        <div className="mb-2 flex items-center gap-2">
          <div className="node-icon flex h-5 w-5 items-center justify-center rounded">
            <TrendingUp className="h-3 w-3" />
          </div>
          <div>
            <div className="text-sm leading-5 font-medium">History</div>
            <div className="text-xs text-text-2">{data.exchange || 'NSE'}</div>
          </div>
        </div>
        <div className="space-y-1">
          <div className="flex items-center justify-between gap-3">
            <span className="text-xs text-text-2">Symbol</span>
            <span className="mono-data text-xs font-medium">{data.symbol || '--'}</span>
          </div>
          <div className="flex items-center justify-between text-xs text-text-2">
            {/* Desktop: the run's interval and range (decision 32), not 1d and 30 days. */}
            <span>{historyFaceInterval(data.interval)}</span>
            <span>{historyFaceRange(data as unknown as Record<string, unknown>)}</span>
          </div>
        </div>
      </div>
      <Handle type="source" position={Position.Bottom} className="!bottom-0 !translate-y-1/2" />
    </div>
  )
})

HistoryNode.displayName = 'HistoryNode'
