// Desktop: the web's file also checks the sign-in links of the other AI apps; that part comes with them.

/** Whole seconds until `expiresAt` (unix seconds), floored at zero; null when there is no deadline. */
export function secondsLeft(expiresAt: number | null, now: number): number | null {
  if (typeof expiresAt !== 'number' || !Number.isFinite(expiresAt)) return null
  return Math.max(0, Math.round((expiresAt * 1000 - now) / 1000))
}

/** Whole seconds as `m:ss`. */
export function formatCountdown(seconds: number): string {
  const minutes = Math.floor(seconds / 60)
  return `${minutes}:${String(seconds % 60).padStart(2, '0')}`
}
