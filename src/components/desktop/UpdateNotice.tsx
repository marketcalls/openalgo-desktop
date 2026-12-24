import { type ReactNode, useEffect } from 'react'
import type { UpdateStatus } from '@/api/updates'
import { useSocketContext } from '@/components/socket/SocketProvider'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Progress } from '@/components/ui/progress'
import { isDesktopShell, openExternal } from '@/lib/desktop'
import { downloadPercent, type PendingWarning, useUpdateStore } from '@/stores/updateStore'

/** Socket.IO event the local server sends whenever the update state changes. */
export const UPDATE_STATUS_EVENT = 'update_status'

/**
 * Desktop-only: the update notice. Reads the update state once, follows
 * the update_status push, and holds the update dialog, which the badge in the
 * header (layout/UpdateBadge) and Check for Updates in the profile menu open.
 * Nothing downloads until the trader chooses Update. Mounted by the layouts,
 * inside SocketProvider.
 */
export function UpdateNotice() {
  const { socket } = useSocketContext()

  useEffect(() => {
    void useUpdateStore.getState().load()
  }, [])

  useEffect(() => {
    if (!socket) return
    const onStatus = (status: UpdateStatus) => useUpdateStore.getState().setStatus(status)
    socket.on(UPDATE_STATUS_EVENT, onStatus)
    return () => {
      socket.off(UPDATE_STATUS_EVENT, onStatus)
    }
  }, [socket])

  return <UpdateDialog />
}

function WarningView({ pending }: { pending: PendingWarning }) {
  const { warning } = pending
  return (
    <Alert variant={warning.level === 'live' ? 'destructive' : 'warning'}>
      <AlertTitle>{warning.title}</AlertTitle>
      <AlertDescription>
        <p>{warning.intro}</p>
        <ul className="mt-2 list-disc space-y-1 pl-5">
          {warning.items.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
        <p className="mt-2">{warning.advice}</p>
      </AlertDescription>
    </Alert>
  )
}

function ReleaseNotes({ notes }: { notes: string | null }) {
  if (!notes) {
    return <p className="text-sm leading-5 text-text-2">The release page lists what is new.</p>
  }
  return (
    <section
      aria-label="Release notes"
      // biome-ignore lint/a11y/noNoninteractiveTabindex: long notes scroll, so the box has to be reachable by keyboard
      tabIndex={0}
      className="max-h-64 overflow-y-auto rounded-md bg-raised p-3 text-sm leading-5 whitespace-pre-wrap"
    >
      {notes}
    </section>
  )
}

function UpdateDialog() {
  const s = useUpdateStore()
  const status = s.status
  const offer = status?.offer ?? null
  const desktop = isDesktopShell()
  const releasePage = offer?.release_url ?? status?.releases_url ?? null

  const openReleasePage = () => {
    if (releasePage) void openExternal(releasePage)
  }

  // A server never asks the update address: its answer to a check is how it is
  // updated, word for word the reason it cannot do so itself. Nothing failed,
  // and trying again would say the same.
  const updatedByHand =
    !offer &&
    status?.state === 'failed' &&
    status.message !== null &&
    status.message === status.manual_reason

  let title = 'Check for updates'
  let description = ''
  let body: ReactNode = null
  let footer: ReactNode = (
    <Button variant="outline" onClick={s.closeDialog}>
      Close
    </Button>
  )

  if (s.pending) {
    const live = s.pending.warning.level === 'live'
    const pending = s.pending
    title = offer ? `Update to ${offer.version}?` : 'Update OpenAlgo Desktop?'
    description = 'Installing the update restarts OpenAlgo.'
    body = <WarningView pending={pending} />
    footer = (
      <>
        <Button variant="outline" onClick={() => useUpdateStore.setState({ pending: null })}>
          Not now
        </Button>
        <Button
          variant={live ? 'destructive' : 'default'}
          disabled={s.busy}
          onClick={() =>
            pending.step === 'install'
              ? s.startUpdate(pending.activity)
              : s.restart(pending.activity)
          }
        >
          {live ? 'Update and restart anyway' : 'Update and restart'}
        </Button>
      </>
    )
  } else if (!status || status.state === 'checking' || (s.busy && !offer)) {
    title = 'Checking for updates'
    description = 'OpenAlgo is asking for the newest version.'
  } else if (status.state === 'up_to_date' || status.state === 'not_checked') {
    title = 'OpenAlgo Desktop is up to date'
    description =
      status.state === 'up_to_date'
        ? `You are on the latest version, ${status.current_version}.`
        : `You are on version ${status.current_version}.`
    footer = (
      <>
        <Button variant="outline" onClick={s.closeDialog}>
          Close
        </Button>
        <Button onClick={s.checkNow} disabled={s.busy}>
          Check again
        </Button>
      </>
    )
  } else if (updatedByHand) {
    title = 'How to update OpenAlgo'
    description = `You are on version ${status.current_version}.`
    body = <p className="text-sm leading-5 break-words">{status.manual_reason}</p>
  } else if (!offer) {
    // A failed check.
    title = 'Could not check for updates'
    description = `You are on version ${status.current_version}.`
    footer = (
      <>
        <Button variant="outline" onClick={s.closeDialog}>
          Close
        </Button>
        <Button onClick={s.checkNow} disabled={s.busy}>
          Try again
        </Button>
      </>
    )
  } else if (status.state === 'downloading') {
    const percent = downloadPercent(status)
    title = `Updating to ${offer.version}`
    description = 'Downloading the update and checking its signature.'
    body = <Progress aria-label="Download progress" tone="accent" value={percent ?? undefined} />
    footer = (
      <Button variant="outline" onClick={s.closeDialog}>
        Hide
      </Button>
    )
  } else if (status.state === 'ready') {
    title = `Version ${offer.version} is ready`
    description = desktop
      ? 'The update is downloaded and its signature checked. Restart OpenAlgo to install it.'
      : 'The update is downloaded. Open OpenAlgo Desktop on this computer to install it.'
    footer = (
      <>
        <Button variant="outline" onClick={s.later}>
          Later
        </Button>
        {desktop && (
          <Button onClick={() => s.restart(s.confirmed)} disabled={s.busy}>
            Restart now
          </Button>
        )}
      </>
    )
  } else if (status.state === 'restarting') {
    title = 'Restarting OpenAlgo'
    description = 'OpenAlgo is restarting to finish the update.'
    footer = null
  } else {
    // available, or a failed download with the offer kept.
    title = `OpenAlgo Desktop ${offer.version} is available`
    description = `You have version ${status.current_version}.`
    body = (
      <div className="space-y-3">
        <ReleaseNotes notes={offer.notes} />
        {status.can_install ? (
          <p className="text-sm leading-5 text-text-2">
            {desktop
              ? 'Update downloads the new version, checks its signature, installs it and restarts OpenAlgo. Nothing is downloaded until you choose Update.'
              : 'Open OpenAlgo Desktop on this computer to install it.'}
          </p>
        ) : (
          <p className="text-sm leading-5">{status.manual_reason}</p>
        )}
      </div>
    )
    footer = status.can_install ? (
      <>
        <Button variant="outline" onClick={s.later}>
          Later
        </Button>
        {desktop && (
          <Button onClick={() => s.startUpdate()} disabled={s.busy}>
            {status.state === 'failed' ? 'Try again' : 'Update'}
          </Button>
        )}
      </>
    ) : (
      <>
        <Button variant="outline" onClick={s.later}>
          Later
        </Button>
        <Button onClick={openReleasePage}>Open the release page</Button>
      </>
    )
  }

  const failed = status?.state === 'failed' && !updatedByHand
  const message = s.error ?? (failed ? status.message : null)

  return (
    <Dialog open={s.dialogOpen} onOpenChange={(open) => (open ? s.openDialog() : s.closeDialog())}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          {description && <DialogDescription>{description}</DialogDescription>}
        </DialogHeader>
        {message && !s.pending && (
          <Alert variant="destructive">
            <AlertDescription>{message}</AlertDescription>
          </Alert>
        )}
        {body}
        {footer && (
          <DialogFooter className="max-md:[&_[data-slot=button]]:h-11">{footer}</DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  )
}
