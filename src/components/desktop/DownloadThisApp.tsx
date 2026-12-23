import { ExternalLink } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'

/** The newest release's page, which lists every installer and its checksums. */
export const DESKTOP_LATEST_RELEASE_URL =
  'https://github.com/marketcalls/openalgo-desktop/releases/latest'

/**
 * Desktop-only: the Download page's OpenAlgo Desktop card. The web's first
 * card offers the OpenAlgo Desktop installers of one version written into
 * the page. Inside the app that would offer the trader the app they are
 * running, at a version that is out of date after the next update, so the
 * desktop shows this instead: new versions come as an in-app update, and
 * the release page has the installers for another computer.
 */
export function DownloadThisApp() {
  return (
    <Card id="openalgo-desktop" className="scroll-mt-24">
      <div className="flex flex-col gap-3 p-4 sm:flex-row sm:items-start sm:justify-between md:p-6">
        <div className="flex min-w-0 flex-col gap-1.5">
          <h2 className="text-2xl leading-8 font-semibold tracking-[-0.02em] text-foreground font-stretch-[112.5%]">
            OpenAlgo Desktop
          </h2>
          <p className="text-sm leading-5 text-text-2">
            This is the app you are using. New versions come as an in-app update, so there is
            nothing to download here. To install OpenAlgo Desktop on another computer, download it
            from the release page.
          </p>
        </div>
        <Button variant="outline" asChild className="shrink-0 self-start max-md:h-11">
          <a href={DESKTOP_LATEST_RELEASE_URL} target="_blank" rel="noopener noreferrer">
            <ExternalLink />
            Release page
          </a>
        </Button>
      </div>
    </Card>
  )
}
