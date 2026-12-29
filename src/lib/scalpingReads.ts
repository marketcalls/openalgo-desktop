/**
 * Desktop: the scalping page's lists while they have not been read. Such a list
 * is not known. It is never shown as an empty one, which would say that the
 * trader holds nothing.
 */
import type { QueryClient, QueryKey, UseQueryResult } from '@tanstack/react-query'

const READ_AGAIN_MS = 5_000

/**
 * Query options of a list that is asked for again by itself until it has been
 * read: without the positions no row can be closed. It is asked for at most
 * every 5 seconds, so that a broker that limits requests is not pressed. The
 * app's own second try, a second after the first, therefore waits until the
 * list has been read once.
 *
 * `shownWith` are the lists it is put together with on the page. They can have
 * been read while this one failed, and a position can have been closed since, so
 * when this one comes back they are forgotten and read again too.
 *
 * `everyMs`: once it has been read, it is read again this often.
 */
export function readUntilKnown<T>(
  client: QueryClient,
  queryKey: QueryKey,
  read: () => Promise<T>,
  shownWith: QueryKey[],
  everyMs?: number
) {
  return {
    queryKey,
    queryFn: async () => {
      const answer = await read()
      const before = client.getQueryState(queryKey)
      if (before?.data === undefined && before?.errorUpdateCount) {
        for (const list of shownWith) forget(client, list)
      }
      return answer
    },
    meta: { untilKnown: true },
    retry: (failures: number) => client.getQueryData(queryKey) !== undefined && failures < 1,
    refetchInterval: (query: { state: { data: unknown } }) =>
      query.state.data === undefined ? READ_AGAIN_MS : (everyMs ?? (false as const)),
  }
}

/** Drops a list and reads it again, unless it is not known and asked for by itself already. */
function forget(client: QueryClient, queryKey: QueryKey) {
  void client.resetQueries({
    queryKey,
    predicate: ({ meta, state }) => !meta?.untilKnown || state.data !== undefined,
  })
}

type Read = Pick<UseQueryResult, 'data' | 'isLoading' | 'errorUpdateCount'>

/**
 * What the page says in place of `what` while one of the `reads` it is made of
 * has no answer, or null once all have one. A read that failed stays told as
 * such while it is tried again, so `next`, what the trader can do, does not
 * come and go.
 */
export function notRead(what: string, reads: Read[], next: string): string | null {
  const missing = reads.filter((read) => read.data === undefined)
  if (missing.length === 0) return null
  const isFirstTry = missing.every((read) => read.isLoading && read.errorUpdateCount === 0)
  if (isFirstTry) return `Reading your ${what}`
  return `Your ${what} could not be read, so none are shown. ${next}`
}
