import { Link } from 'react-router'
import { istTime } from '@/lib/agent/istTime'
import type { AgentReport } from '@/lib/agent/reports'

/** Which automation a report came from and when its run finished, with a link to the run. */
export function ReportCaption({ report }: { report: AgentReport | null }) {
  if (!report) return null
  const when = report.at ? istTime(report.at) : null
  return (
    <p
      className="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground"
      data-testid="report-caption"
    >
      <span className="font-medium text-foreground">{report.routine}</span>
      {when ? <span>{when}</span> : null}
      {report.runChat !== null ? (
        <Link
          to={`/agent/c/${report.runChat}`}
          className="underline underline-offset-4"
          aria-label={`See run of ${report.routine}${when ? `, ${when}` : ''}`}
        >
          See run
        </Link>
      ) : null}
    </p>
  )
}
