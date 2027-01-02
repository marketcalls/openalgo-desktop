/**
 * The bots and their conversations beside the agent chat.
 *
 * Each bot is a row that opens to its chats, newest first; the built-in bot,
 * which every chat without a bot belongs to, comes first. A bot's chats are
 * fetched when it is opened, so a long history under one bot costs nothing
 * while it is closed.
 *
 * Five decisions here are load bearing, and the obvious implementation of each
 * one is wrong:
 *
 * - **New chat creates nothing.** It resets the local thread and stops. The
 *   stream route opens a conversation when a request names none, so the first
 *   message of a new thread is a single round trip and the row appears with a
 *   title already on it. Pre-creating one here would litter this list with
 *   empty threads every time somebody clicked New chat and changed their mind.
 * - **Leaving a thread abandons the fetch that was opening it.** Every open is
 *   guarded by a token, and New chat and a successful delete both bump it, so a
 *   detail request that resolves after the operator moved on is dropped instead
 *   of replacing the empty thread they just started with the conversation they
 *   just left, or with one that no longer exists.
 * - **Opening a conversation hands its messages up already hydrated.** The
 *   sidebar fetches the detail and converts it with `hydrateMessages`, so the
 *   caller does one thing with the result: `setConversation(id, messages)`.
 *   Usage lives in each row's notices sidecar, so a thread reloaded any other
 *   way loses its token and cost badges and the header total under-reports.
 * - **The list is not the page.** A failed load renders an error inside this
 *   column with a retry, never as a page-level failure: the chat is what the
 *   operator came for and it works perfectly well with no history beside it.
 * - **An answer does not hold the list.** The server writes a chat's answer to
 *   the end whether or not it is on screen, so another chat can be opened or
 *   started mid-answer, and a chat still answering says so and can be
 *   followed again by opening it. `busy` is only for work that leaving would
 *   lose.
 *
 * The collapsed state is remembered per browser under an `oa-` key, and a
 * viewport too narrow to hold both the list and a readable answer starts
 * collapsed when there is no stored preference.
 */

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  AlertCircle,
  CalendarClock,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Search,
} from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  type AgentSurface,
  agentErrorMessage,
  agentQueryKeys,
  type BotListing,
  type Conversation,
  deleteConversation,
  getConversation,
  listBots,
} from '@/api/agent'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { automationsPath } from '@/lib/agent/automations'
import { botOf, builtinOf } from '@/lib/agent/builtinBot'
import { hydrateMessages } from '@/lib/agent/hydrate'
import { SEARCH_ARIA_KEYS, SEARCH_KEYS, useSearchShortcut } from '@/lib/agent/searchShortcut'
import type { AgentMessage } from '@/lib/agent/useAgentStream'
import { cn } from '@/lib/utils'
import { ArchivedBots } from './ArchivedBots'
import { type BotActions, BotSection, titleOf } from './BotSection'
import { ChatSearch, ChatSearchBox, SEARCH_LABEL } from './ChatSearch'
import { InboxButton } from './Inbox'
import { SidebarIconLink } from './SidebarIconButton'

/** Where the collapsed preference is remembered, namespaced like every oa- key. */
const COLLAPSED_KEY = 'oa-agent-sidebar-collapsed'

/** Below this the list and a readable answer cannot share the viewport. */
const NARROW_VIEWPORT = '(max-width: 767px)'

/** Every chat list, whichever surfaces it names. */
const CONVERSATIONS_KEY = [...agentQueryKeys.all, 'conversations'] as const

/** How many placeholder rows the first load shows. */
const SKELETON_ROWS = 5

/**
 * Read the remembered collapsed state.
 *
 * Storage can throw outright in a browser configured to block site data, so
 * every access is guarded: a sidebar that will not render because localStorage
 * is off is a worse failure than one that forgets its width.
 *
 * @returns True to start collapsed.
 */
function readCollapsed(): boolean {
  try {
    const stored = window.localStorage.getItem(COLLAPSED_KEY)
    if (stored === '1') return true
    if (stored === '0') return false
  } catch {
    // No stored preference is readable. Fall through to the viewport default.
  }
  try {
    return window.matchMedia(NARROW_VIEWPORT).matches
  } catch {
    return false
  }
}

/** What the list shows when the bots cannot be read: the built-in bot alone. */
const NO_BOTS: BotListing = { bots: [], builtin: builtinOf(undefined), toolkits: [] }

/** A bot's place in the list of opened ones. */
function sectionKey(botId: number | null): string {
  return botId === null ? 'builtin' : String(botId)
}

export interface ConversationSidebarProps extends BotActions {
  /** The conversation on screen, or null for a thread not yet written to. */
  activeId: number | null
  /** The bot of the chat on screen, or of the new chat about to open; null is the built-in bot. */
  activeBotId?: number | null
  /** Which surfaces to list. Chat by default; a page may pass several. */
  surface?: AgentSurface | readonly AgentSurface[]
  /** True while leaving the chat would lose something. Every action that leaves it is disabled. */
  busy?: boolean
  /** True while the chat on screen is answering; the list refreshes as that starts and ends. */
  answering?: boolean
  /** Clear the thread and start fresh with a bot. Must not create a conversation row. */
  onNewChat: (botId: number | null) => void
  /**
   * Load a stored conversation, with its messages already hydrated. `focus` is
   * the stored message a search result opened it on.
   */
  onSelect: (
    id: number,
    messages: AgentMessage[],
    conversation: Conversation,
    focus?: number
  ) => void
  /** Bring a message of the chat on screen into view; false when it is not there. */
  onFocusMessage?: (messageId: number) => boolean
  /** Start a new bot. Absent, bots are not made here. */
  onCreateBot?: () => void
  className?: string
}

/**
 * Read the chat lists again whenever `edge` changes. A turn starting marks its
 * chat answering, a new chat's first answer gives it a row, and a finished
 * turn renames a new chat and bumps updated_at, so the lists follow those
 * edges rather than a timer.
 */
function useRefreshOn(edge: string): void {
  const queryClient = useQueryClient()
  const lastEdge = useRef(edge)
  useEffect(() => {
    if (lastEdge.current === edge) return
    lastEdge.current = edge
    void queryClient.invalidateQueries({ queryKey: CONVERSATIONS_KEY })
  }, [edge, queryClient])
}

/**
 * The bots and their conversations, newest first under each bot.
 *
 * @param props - See {@link ConversationSidebarProps}.
 */
export function ConversationSidebar({
  activeId,
  activeBotId = null,
  surface = 'chat',
  busy = false,
  answering = false,
  onNewChat,
  onSelect,
  onFocusMessage,
  onCreateBot,
  onEditBot,
  onOpenMemory,
  onOpenJournal,
  onExportBot,
  onArchiveBot,
  onDeleteBot,
  className,
}: ConversationSidebarProps) {
  const queryClient = useQueryClient()
  const [collapsed, setCollapsed] = useState(readCollapsed)
  const [openingId, setOpeningId] = useState<number | null>(null)
  const [openError, setOpenError] = useState<string | null>(null)
  const [deleteError, setDeleteError] = useState<string | null>(null)
  const [pendingDelete, setPendingDelete] = useState<Conversation | null>(null)
  const [query, setQuery] = useState('')
  const activeKey = sectionKey(activeBotId)
  const [opened, setOpened] = useState<ReadonlySet<string>>(() => new Set([activeKey]))
  // The bot of the chat on screen is always open, so its row is never hidden.
  // Adjusted while rendering, as React advises for state that follows a prop.
  const [shownKey, setShownKey] = useState(activeKey)
  if (shownKey !== activeKey) {
    setShownKey(activeKey)
    if (!opened.has(activeKey)) setOpened(new Set([...opened, activeKey]))
  }

  useEffect(() => {
    try {
      window.localStorage.setItem(COLLAPSED_KEY, collapsed ? '1' : '0')
    } catch {
      // Remembering the preference is a convenience, not a requirement.
    }
  }, [collapsed])

  const listing = useQuery({
    queryKey: agentQueryKeys.bots(),
    queryFn: listBots,
    staleTime: 30_000,
  })
  const { bots, builtin } = listing.data ?? NO_BOTS
  const shown = useMemo(() => [builtin, ...bots.filter((bot) => !bot.archived)], [bots, builtin])
  const botName = useCallback(
    (botId: number | null) => (botOf(listing.data, botId) ?? builtin).name,
    [builtin, listing.data]
  )
  const actions = useMemo<BotActions>(
    () => ({ onEditBot, onOpenMemory, onOpenJournal, onExportBot, onArchiveBot, onDeleteBot }),
    [onArchiveBot, onDeleteBot, onEditBot, onExportBot, onOpenJournal, onOpenMemory]
  )

  useRefreshOn(`${answering}:${activeId}:${busy}`)

  // A click while an earlier fetch is still in flight wins, so the thread never
  // ends up showing the conversation the operator moved on from.
  const openToken = useRef(0)

  const handleOpen = useCallback(
    async (id: number, focus?: number) => {
      if (busy || (id === activeId && focus === undefined)) return
      const token = openToken.current + 1
      openToken.current = token
      setOpeningId(id)
      setOpenError(null)
      try {
        const detail = await getConversation(id, focus)
        if (openToken.current !== token) return
        const loaded = hydrateMessages(detail.messages, detail.openRequests)
        onSelect(id, loaded, detail.conversation, focus)
      } catch (cause) {
        if (openToken.current !== token) return
        setOpenError(agentErrorMessage(cause, 'Could not open that conversation'))
      } finally {
        if (openToken.current === token) setOpeningId(null)
      }
    },
    [activeId, busy, onSelect]
  )

  // Abandon whatever open is in flight. The fetch checks this token before it
  // hands its messages up, so a conversation the operator has moved on from
  // can no longer arrive late and replace the thread they are looking at.
  const abandonOpen = useCallback(() => {
    openToken.current += 1
    setOpeningId(null)
  }, [])

  // Every route back to an empty thread goes through here, so New chat and a
  // delete of the open conversation cannot differ in what they forget.
  const startFresh = useCallback(
    (botId: number | null) => {
      abandonOpen()
      setOpenError(null)
      onNewChat(botId)
    },
    [abandonOpen, onNewChat]
  )
  const newChat = () => startFresh(activeBotId)

  const remove = useMutation({
    mutationFn: (id: number) => deleteConversation(id),
    onSuccess: (_ack, id) => {
      setPendingDelete(null)
      setDeleteError(null)
      void queryClient.invalidateQueries({ queryKey: CONVERSATIONS_KEY })
      // A row deleted while it was opening must not still land: that fetch is
      // carrying the messages of a conversation that no longer exists.
      if (openingId === id) abandonOpen()
      // The thread on screen is the one that just stopped existing, so it goes
      // back to the empty state rather than to a conversation id that 404s on
      // the next message.
      if (id === activeId) startFresh(activeBotId)
    },
    onError: (cause) => {
      setDeleteError(agentErrorMessage(cause, 'Could not delete that conversation'))
    },
  })

  const searchBox = useRef<HTMLInputElement | null>(null)
  const focusSearchOnExpand = useRef(false)
  const searchRef = useCallback((node: HTMLInputElement | null) => {
    searchBox.current = node
    if (node && focusSearchOnExpand.current) {
      focusSearchOnExpand.current = false
      node.focus()
    }
  }, [])
  const openSearch = useCallback(() => {
    const box = searchBox.current
    if (box) {
      box.focus()
      box.select()
      return
    }
    focusSearchOnExpand.current = true
    setCollapsed(false)
  }, [])
  useSearchShortcut(openSearch)

  /**
   * Open a found message. One of the chat on screen is only brought into view,
   * unless the page does not have it: it is older than the messages loaded, or
   * was written since and has no stored id yet. The chat is then read again.
   */
  const openFound = useCallback(
    (id: number, messageId: number) => {
      setQuery('')
      if (id === activeId && onFocusMessage?.(messageId)) return
      void handleOpen(id, messageId)
    },
    [activeId, handleOpen, onFocusMessage]
  )

  const toggle = useCallback((botId: number | null) => {
    const key = sectionKey(botId)
    setOpened((current) => {
      const next = new Set(current)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      return next
    })
  }, [])

  const pages = (
    <>
      <InboxButton
        bots={listing.data ?? NO_BOTS}
        busy={busy}
        onOpenChat={(id) => void handleOpen(id)}
      />
      <SidebarIconLink to={automationsPath('all')} label="Automations">
        <CalendarClock className="h-4 w-4" aria-hidden />
      </SidebarIconLink>
    </>
  )

  if (collapsed) {
    return (
      <div
        className={cn(
          'flex w-12 shrink-0 flex-col items-center gap-1 border-r border-border py-2.5',
          className
        )}
      >
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          onClick={() => setCollapsed(false)}
          aria-label="Show conversations"
          title="Show conversations"
        >
          <PanelLeftOpen className="h-4 w-4" aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          onClick={openSearch}
          aria-label={SEARCH_LABEL}
          aria-keyshortcuts={SEARCH_ARIA_KEYS}
          title={`${SEARCH_LABEL} (${SEARCH_KEYS})`}
        >
          <Search className="h-4 w-4" aria-hidden />
        </Button>
        {pages}
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          onClick={newChat}
          disabled={busy}
          aria-label="New chat"
          title="New chat"
        >
          <Plus className="h-4 w-4" aria-hidden />
        </Button>
      </div>
    )
  }

  return (
    <aside
      className={cn('flex w-64 shrink-0 flex-col border-r border-border', className)}
      aria-label="Conversations"
    >
      <div className="flex shrink-0 items-center gap-1 px-2 py-2.5">
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="min-w-0 flex-1 justify-start"
          onClick={newChat}
          disabled={busy}
        >
          <Plus className="h-4 w-4" aria-hidden />
          New chat
        </Button>
        {pages}
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          onClick={() => setCollapsed(true)}
          aria-label="Hide conversations"
          title="Hide conversations"
        >
          <PanelLeftClose className="h-4 w-4" aria-hidden />
        </Button>
      </div>

      <ChatSearchBox
        query={query}
        onQuery={setQuery}
        onClear={() => {
          setQuery('')
          searchBox.current?.focus()
        }}
        inputRef={searchRef}
      />

      <ChatSearch query={query} surface={surface} busy={busy} botName={botName} onOpen={openFound}>
        {listing.isPending ? (
          <div className="space-y-1.5 px-0.5 pt-1">
            {Array.from({ length: SKELETON_ROWS }, (_, index) => (
              <Skeleton key={`row-${index}`} className="h-9 w-full" />
            ))}
          </div>
        ) : (
          <>
            {shown.map((bot) => (
              <BotSection
                key={sectionKey(bot.id)}
                bot={bot}
                open={opened.has(sectionKey(bot.id))}
                onToggle={toggle}
                surface={surface}
                activeId={activeId}
                openingId={openingId}
                busy={busy}
                actions={actions}
                onOpen={handleOpen}
                onNewChat={startFresh}
                onDelete={(conversation) => {
                  setDeleteError(null)
                  setPendingDelete(conversation)
                }}
              />
            ))}
            {listing.isError && (
              // Inline, and only here: the chat beside works without this list,
              // so a failed load must not take the page down with it.
              <p className="flex items-start gap-1.5 px-2 py-1 text-xs leading-relaxed text-loss">
                <AlertCircle className="mt-px h-3.5 w-3.5 shrink-0" aria-hidden />
                <span>{agentErrorMessage(listing.error, 'Could not load your bots')}</span>
              </p>
            )}
          </>
        )}
      </ChatSearch>

      <div className="flex shrink-0 items-center justify-between gap-1 border-t border-border px-2 py-1.5">
        {onCreateBot && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="justify-start"
            onClick={onCreateBot}
            disabled={busy}
          >
            <Plus className="h-4 w-4" aria-hidden />
            New bot
          </Button>
        )}
        <ArchivedBots bots={bots} busy={busy} onDeleteBot={onDeleteBot} />
      </div>

      {(openError || deleteError) && (
        <p className="shrink-0 border-t border-border px-3 py-2 text-[11px] leading-relaxed text-destructive">
          {openError ?? deleteError}
        </p>
      )}

      <AlertDialog
        open={pendingDelete !== null}
        onOpenChange={(open) => {
          if (!open) setPendingDelete(null)
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete this conversation?</AlertDialogTitle>
            <AlertDialogDescription>
              {pendingDelete ? `"${titleOf(pendingDelete)}" and every message in it go. ` : null}
              This cannot be undone. Audit rows are kept: they are a trade record and they outlive
              the conversation the trade was typed into.
            </AlertDialogDescription>
          </AlertDialogHeader>
          {deleteError && (
            // Inside the dialog, not only under it. This is a modal with a
            // full-screen overlay, so the sidebar's own error line is covered
            // while it is open and a refused delete would read as the Delete
            // button having done nothing at all.
            <p className="flex items-start gap-1.5 text-sm leading-relaxed text-destructive">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
              <span>{deleteError}</span>
            </p>
          )}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={remove.isPending}>Cancel</AlertDialogCancel>
            <AlertDialogAction
              className={buttonVariants({ variant: 'destructive' })}
              onClick={(event) => {
                // The dialog closes itself on action; the row is only gone once
                // the server says so, so the close is driven by the mutation.
                event.preventDefault()
                if (pendingDelete) remove.mutate(pendingDelete.id)
              }}
              disabled={remove.isPending}
            >
              {remove.isPending ? 'Deleting' : 'Delete'}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </aside>
  )
}
