/**
 * What the sidebar's search over every past chat finds, in place of the list
 * while the box at the top (`SidebarTopRow`) holds a search.
 *
 * Each row names its chat, who wrote the message and when, and shows the
 * line around the match with the match marked, newest first. Choosing one
 * clears the search and opens that chat on that message.
 */

import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { AlertCircle, Loader2 } from 'lucide-react'
import { type ReactNode, useEffect, useState } from 'react'
import {
  type AgentSurface,
  agentErrorMessage,
  agentQueryKeys,
  type MessageHit,
  SEARCH_MIN_CHARS,
  searchMessages,
} from '@/api/agent'
import { formatRelative } from '@/lib/agent/relativeTime'
import { cn } from '@/lib/utils'
import { TradingTag } from './TradingTag'

/** How long typing must pause before the search runs, in ms. */
const SEARCH_DEBOUNCE_MS = 250

/** How many hits one search shows; a full page says more may match. */
const SEARCH_SHOWN = 40

/** `query` once typing has paused; empty until it first has, so a search starts after the pause too. */
function useSettledQuery(query: string): string {
  const [settled, setSettled] = useState('')
  useEffect(() => {
    const timer = setTimeout(() => setSettled(query), SEARCH_DEBOUNCE_MS)
    return () => clearTimeout(timer)
  }, [query])
  return settled
}

function isSearching(query: string): boolean {
  return query.trim().length >= SEARCH_MIN_CHARS
}

interface ChatSearchProps {
  /** What the box holds. */
  query: string
  surface: AgentSurface | readonly AgentSurface[]
  busy: boolean
  /** The name of the bot an answer is from; null is the built-in bot. */
  botName: (botId: number | null) => string
  /** Open a chat on one of its messages. */
  onOpen: (conversationId: number, messageId: number) => void
  /** What the list shows while the box holds no search. */
  children: ReactNode
}

export function ChatSearch({ children, ...search }: ChatSearchProps) {
  const { query } = search
  return (
    // Scroll padding covers the pinned New bot row (up to 44 on a phone, 36 on a
    // tablet) and the 8 of padding it sticks above, so a chat row that focus
    // scrolls into view lands above that row rather than under it.
    <div className="flex min-h-0 flex-1 scroll-pb-14 flex-col gap-1 overflow-y-auto px-2 pt-2 pb-2 max-md:scroll-pb-16">
      {isSearching(query) ? <MessageSearchResults {...search} /> : children}
    </div>
  )
}

type MessageSearchResultsProps = Omit<ChatSearchProps, 'children'>

export function MessageSearchResults({
  query,
  surface,
  busy,
  botName,
  onOpen,
}: MessageSearchResultsProps) {
  const settled = useSettledQuery(query.trim())
  const params = { q: settled, surface, limit: SEARCH_SHOWN }
  const results = useQuery({
    queryKey: agentQueryKeys.search(params),
    queryFn: ({ signal }) => searchMessages(params, signal),
    enabled: isSearching(settled),
    placeholderData: keepPreviousData,
    staleTime: 10_000,
  })
  const hits = results.data ?? []

  if (results.isError) {
    return (
      <p
        role="alert"
        className="flex items-start gap-1.5 px-2 py-1 text-xs leading-relaxed text-loss"
      >
        <AlertCircle className="mt-px h-3.5 w-3.5 shrink-0" aria-hidden />
        <span>{agentErrorMessage(results.error, 'Could not search your chats')}</span>
      </p>
    )
  }
  if (results.isPending || !isSearching(settled)) {
    return (
      <p className="flex items-center gap-1.5 px-2 py-1 text-xs text-text-3">
        <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden />
        Searching
      </p>
    )
  }
  return (
    <section aria-label="Messages found">
      <p className="px-2 pt-1 pb-0.5 text-xs text-text-3" aria-live="polite">
        {hits.length === 0
          ? `No messages contain "${settled}"`
          : `Messages, ${hits.length}${hits.length === SEARCH_SHOWN ? ' or more' : ''}`}
      </p>
      <ul className="space-y-0.5">
        {hits.map((hit) => (
          <li key={hit.message_id}>
            <HitRow hit={hit} author={authorOf(hit, botName)} busy={busy} onOpen={onOpen} />
          </li>
        ))}
      </ul>
    </section>
  )
}

function authorOf(hit: MessageHit, botName: (botId: number | null) => string): string {
  if (hit.role !== 'user') return botName(hit.bot_id)
  return hit.origin ? 'OpenAlgo' : 'You'
}

function HitRow({
  hit,
  author,
  busy,
  onOpen,
}: { hit: MessageHit; author: string } & Pick<ChatSearchProps, 'busy' | 'onOpen'>) {
  const title = hit.title?.trim() || 'Untitled conversation'
  const end = hit.match_start + hit.match_length
  const match = hit.snippet.slice(hit.match_start, end)
  return (
    <button
      type="button"
      onClick={() => onOpen(hit.conversation_id, hit.message_id)}
      disabled={busy}
      className="flex w-full flex-col items-start gap-0.5 rounded-md px-2.5 py-1.5 text-left transition-colors duration-120 hover:bg-raised focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none pointer-coarse:py-2.5"
    >
      <span className="flex w-full min-w-0 items-baseline gap-1.5 text-xs leading-tight text-text-3">
        <span className="truncate font-medium text-foreground">{title}</span>
        <span className="shrink-0">{formatRelative(hit.created_at)}</span>
        <TradingTag conversation={hit} className="shrink-0" />
      </span>
      <span
        className={cn(
          'line-clamp-2 w-full text-xs leading-snug break-words',
          hit.role === 'user' ? 'text-foreground' : 'text-text-2'
        )}
      >
        <span className="font-medium">{author}: </span>
        {hit.snippet.slice(0, hit.match_start)}
        {match && <mark className="rounded-sm bg-brand-soft px-0.5 text-foreground">{match}</mark>}
        {hit.snippet.slice(end)}
      </span>
    </button>
  )
}
