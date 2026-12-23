import { CircleArrowUp } from 'lucide-react'
import { Button } from '@/components/ui/button'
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
 */
export function UpdateBadge() {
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
