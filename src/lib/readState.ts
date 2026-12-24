/** What a page knows of a list it asked for, as useBookRead answers it. */
export interface ReadState {
  known: boolean
  error: string | null
}

/** What a list with no rows says: that it is empty only once it was read. */
export function emptyListText(read: ReadState, empty: string): string {
  if (read.known) return empty
  return read.error ? 'Not known: OpenAlgo could not read this' : 'Loading...'
}

/** The count beside a list's title, never a 0 for a list that was not read. */
export function listCountText(read: ReadState, count: string): string | undefined {
  if (read.known) return count
  return read.error ? 'Not known' : undefined
}
