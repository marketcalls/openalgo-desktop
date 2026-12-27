/** Longer than any one reason, and short enough for a toast. */
const LONGEST = 400

/**
 * What the server said of a failed Close or Close All, whatever the status
 * (web openalgo#2910, `serverMessage` on the Positions page). The advice to
 * check the order book before closing again comes with a 5xx, which
 * `serverSentence` does not pass on: without it a second press could reverse
 * the position.
 *
 * Desktop: Close All names every position still open, so a long message is
 * cut, not hidden.
 *
 * @returns The server's sentence, or `fallback` when there is none, or a
 *   broker's web page or an object came in its place.
 */
export function closeFailure(error: unknown, fallback: string): string {
  const { response } = error as { response?: { data?: { message?: unknown } } }
  const message = response?.data?.message
  if (typeof message !== 'string' || /<\/?[a-z!]/i.test(message)) return fallback
  const said = message.trim()
  if (said.length > LONGEST) return `${said.slice(0, LONGEST - 3)}...`
  return said || fallback
}
