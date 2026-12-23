import { Notice } from '@/components/ui/alert'

/**
 * Desktop departure on the Diagnostics page's Host panel: OpenAlgo Desktop
 * is not supported on a Raspberry Pi, and OpenAlgo web is.
 */
export function RaspberryPiNote() {
  return (
    <div className="px-(--card-pad) py-3">
      <Notice tone="warning" role="note" aria-label="Raspberry Pi not supported">
        OpenAlgo Desktop does not support Raspberry Pi. Run{' '}
        <a
          href="https://github.com/marketcalls/openalgo"
          target="_blank"
          rel="noopener noreferrer"
          className="font-medium underline underline-offset-4"
        >
          OpenAlgo web
        </a>{' '}
        on your Pi instead.
      </Notice>
    </div>
  )
}
