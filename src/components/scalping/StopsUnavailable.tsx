/**
 * Desktop addition (re-audit NEW-TR-07): the saved stop-losses could not be
 * read, so the stops shown are the last ones read and may be out of date.
 * The web shows an empty list instead, which reads as "nothing is
 * protected" while the stops the server holds go on.
 */
export const STOPS_UNAVAILABLE_TEXT =
  'Saved stop-losses could not be read; the stops shown may be out of date. The ones OpenAlgo already holds go on as before.'

export function StopsUnavailable({ show }: { show: boolean }) {
  if (!show) return null
  return (
    <span role="alert" className="text-xs leading-4 text-loss">
      {STOPS_UNAVAILABLE_TEXT}
    </span>
  )
}
