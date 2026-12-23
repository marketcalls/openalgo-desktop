import { type EmptyHealthStats, type HealthStats, hasHealthSamples } from '@/api/health'
import { RULE_LINE } from '@/lib/classes'
import { cn } from '@/lib/utils'

/**
 * Desktop: an empty statistics window has no figures to show (the groups
 * come back empty), so the Health Monitor says why instead.
 */
export function NoHealthSamples({ stats }: { stats: HealthStats | EmptyHealthStats | null }) {
  if (!stats || hasHealthSamples(stats)) return null
  return (
    <p className={cn('border-b px-3 py-3 text-sm leading-5 text-text-2 xl:px-4', RULE_LINE)}>
      No health samples in the last {stats.time_period_hours} hours yet. OpenAlgo records one every
      minute while it runs; check back shortly.
    </p>
  )
}
