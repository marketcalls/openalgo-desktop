import { CircleArrowUp } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import { downloadPercent, useUpdateStore } from '@/stores/updateStore'

/** The update states in which the header offers the newer version. */
const OFFERED = new Set(['available', 'downloading', 'ready', 'failed'])

/**
 * A newer OpenAlgo Desktop release, in the header: the web's quiet badge.
 *
 * Desktop: the web's badge opens a panel with the commands that update a
 * server install. This app updates itself, so the badge opens its update
 * dialog instead (components/desktop/UpdateNotice), and says when a download
 * runs or waits for a restart. Later hides it for this version until the next
 * start.
 *
 * `compact` is the icon alone, for a header with no room for the words: the
 * charting terminal, the Flow editor, the Playground and Historify, which draw
 * their own header in place of the app's bar. `className` gives it the size of
 * the buttons beside it there.
 */
export function UpdateBadge({
  compact = false,
  className,
}: {
  compact?: boolean
  className?: string
}) {
  const status = useUpdateStore((state) => state.status)
  const dismissedVersion = useUpdateStore((state) => state.dismissedVersion)
  const openDialog = useUpdateStore((state) => state.openDialog)

  const offer = status?.offer
  if (!status || !offer || !OFFERED.has(status.state)) return null
  if (offer.version === dismissedVersion) return null

  const percent = downloadPercent(status)
  let label = `v${offer.version} available`
  let title = `OpenAlgo Desktop ${offer.version} is available`
  if (status.state === 'downloading') {
    label = percent === null ? 'Downloading' : `Downloading ${percent}%`
    title = `Downloading OpenAlgo Desktop ${offer.version}`
  } else if (status.state === 'ready') {
    label = `v${offer.version} ready`
    title = `OpenAlgo Desktop ${offer.version} is ready to install`
  }

  if (compact) {
    return (
      <Button
        variant="outline"
        size="icon-sm"
        className={cn('shrink-0', className)}
        aria-label={title}
        title={title}
        onClick={openDialog}
      >
        <CircleArrowUp aria-hidden="true" />
      </Button>
    )
  }

  return (
    <Button
      variant="outline"
      // Drawn 32 high on every screen; on phones an invisible band takes
      // the tap target to 44 without crowding the 48px bar.
      className="relative px-2.5 text-xs before:absolute before:inset-x-0 before:-inset-y-1.5 md:before:hidden"
      aria-label={title}
      title={title}
      onClick={openDialog}
    >
      <CircleArrowUp className="size-4" aria-hidden="true" />
      {/* From md the tabs need the room, so the label waits for 2xl. */}
      <span className="md:hidden">Update</span>
      <span className="hidden 2xl:inline">{label}</span>
    </Button>
  )
}
