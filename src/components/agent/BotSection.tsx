/** One bot in the agent's sidebar: its row, its "..." menu and its chats. */

import { useQuery } from '@tanstack/react-query'
import { AlertCircle, ChevronRight, Loader2, Plus, Trash2 } from 'lucide-react'
import { useId, useMemo, useState } from 'react'
import {
  type AgentSurface,
  type AnyBot,
  agentErrorMessage,
  agentQueryKeys,
  type Bot,
  botRef,
  type Conversation,
  isOwnBot,
  type ListConversationsParams,
  listConversations,
} from '@/api/agent'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import type { MemoryBot } from '@/lib/agent/memory'
import { formatRelative } from '@/lib/agent/relativeTime'
import { cn } from '@/lib/utils'
import { BotAvatar } from './BotAvatar'
import { BotRowMenu } from './BotRowMenu'
import { RunningLine } from './RunningLine'
import { TradingTag } from './TradingTag'

/** How many of a bot's chats show before "Show all". */
const CHATS_SHOWN = 6

const NO_CHATS: Conversation[] = []

/** A control that shows on hover, and always on keyboard focus and on touch. */
const ON_HOVER =
  'opacity-0 group-hover:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100'

/**
 * What to call a conversation in the list.
 *
 * The stream route titles a new conversation from its first message, so a row
 * with no title is one whose first turn never finished writing.
 */
export function titleOf(conversation: Conversation): string {
  const title = conversation.title?.trim()
  return title || 'Untitled conversation'
}

/** The full timestamp, for the hover the short label cannot carry. */
function fullStamp(iso: string | null | undefined): string {
  if (!iso) return ''
  const stamp = new Date(iso)
  return Number.isFinite(stamp.getTime()) ? stamp.toLocaleString() : ''
}

/** What a bot's row can do besides opening its chats; each shows only when it is given. */
export interface BotActions {
  /** Open a bot's settings, the built-in bot's too. */
  onEditBot?: (bot: AnyBot) => void
  /** Open what a bot remembers, the built-in bot's too. */
  onOpenMemory?: (bot: MemoryBot) => void
  /** Open a bot's journal, the built-in bot's too. */
  onOpenJournal?: (bot: MemoryBot) => void
  /** Ask what a bot's file holds, the built-in bot's too. */
  onExportBot?: (bot: MemoryBot) => void
  /** Ask to archive a bot. */
  onArchiveBot?: (bot: Bot) => void
  /** Ask to delete a bot. */
  onDeleteBot?: (bot: Bot) => void
}

interface BotSectionProps {
  bot: AnyBot
  open: boolean
  onToggle: (id: number | null) => void
  surface: AgentSurface | readonly AgentSurface[]
  activeId: number | null
  openingId: number | null
  busy: boolean
  actions: BotActions
  onOpen: (id: number) => void
  onNewChat: (botId: number | null) => void
  onDelete: (conversation: Conversation) => void
}

export function BotSection({
  bot,
  open,
  onToggle,
  surface,
  activeId,
  openingId,
  busy,
  actions,
  onOpen,
  onNewChat,
  onDelete,
}: BotSectionProps) {
  const listId = useId()
  const params = useMemo<ListConversationsParams>(
    () => ({ surface, bot_id: botRef({ id: bot.id }) }),
    [surface, bot.id]
  )
  const chats = useQuery({
    queryKey: agentQueryKeys.conversations(params),
    queryFn: () => listConversations(params),
    // The server orders by updated_at descending, so the list arrives newest
    // first and re-sorting here would only be a second opinion about the same
    // column.
    staleTime: 15_000,
    enabled: open,
  })

  return (
    <section aria-label={bot.name}>
      <BotRow
        bot={bot}
        open={open}
        listId={listId}
        fetching={open && chats.isFetching && !chats.isPending}
        answering={(chats.data ?? NO_CHATS).some((chat) => chat.running)}
        busy={busy}
        actions={actions}
        onToggle={onToggle}
        onNewChat={onNewChat}
      />
      {open && (
        <div id={listId} className="pb-1 pl-5">
          {chats.isPending ? (
            <div className="space-y-1.5 pt-1">
              <Skeleton className="h-8 w-full" />
              <Skeleton className="h-8 w-full" />
            </div>
          ) : chats.isError ? (
            <ChatsFailed
              message={agentErrorMessage(chats.error, 'Could not load these chats')}
              onRetry={() => void chats.refetch()}
            />
          ) : (
            <ChatList
              chats={chats.data}
              color={bot.color}
              activeId={activeId}
              openingId={openingId}
              busy={busy}
              onOpen={onOpen}
              onDelete={onDelete}
            />
          )}
        </div>
      )}
    </section>
  )
}

interface BotRowProps {
  bot: AnyBot
  open: boolean
  listId: string
  fetching: boolean
  /** Any of its chats is being answered, which its mascot shows. */
  answering: boolean
  busy: boolean
  actions: BotActions
  onToggle: (id: number | null) => void
  onNewChat: (botId: number | null) => void
}

/** A bot's row: opens its chats, and its "..." menu, which a right-click opens too. */
function BotRow({
  bot,
  open,
  listId,
  fetching,
  answering,
  busy,
  actions,
  onToggle,
  onNewChat,
}: BotRowProps) {
  const [menuOpen, setMenuOpen] = useState(false)
  const { onEditBot, onOpenMemory, onOpenJournal, onExportBot, onArchiveBot, onDeleteBot } = actions
  const own = isOwnBot(bot) ? bot : null
  const hasMenu = Boolean(
    onEditBot ||
      onOpenMemory ||
      onOpenJournal ||
      onExportBot ||
      (own && (onArchiveBot || onDeleteBot))
  )
  return (
    <div
      className="group flex items-center gap-0.5 rounded-md pr-1 transition-colors duration-120 hover:bg-raised motion-reduce:transition-none"
      onContextMenu={(event) => {
        if (!hasMenu) return
        event.preventDefault()
        setMenuOpen(true)
      }}
    >
      <button
        type="button"
        onClick={() => onToggle(bot.id)}
        aria-expanded={open}
        aria-controls={listId}
        className="flex min-w-0 flex-1 items-center gap-2 rounded-md py-1.5 pl-1.5 text-left focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring pointer-coarse:py-2.5"
      >
        <ChevronRight
          className={cn(
            'h-3 w-3 shrink-0 text-text-3 transition-transform motion-reduce:transition-none',
            open && 'rotate-90'
          )}
          aria-hidden
        />
        <BotAvatar
          color={bot.color}
          faceColor={bot.face_color}
          shape={bot.shape}
          size={26}
          state={answering ? 'working' : 'idle'}
        />
        <span className="truncate text-sm font-medium text-foreground">{bot.name}</span>
        {fetching && <Loader2 className="h-3 w-3 shrink-0 animate-spin text-text-3" aria-hidden />}
      </button>
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        className={cn(
          'size-7 text-text-3 hover:text-foreground max-md:size-11 md:pointer-coarse:size-9',
          ON_HOVER
        )}
        onClick={() => onNewChat(bot.id)}
        disabled={busy}
        aria-label={`New chat with ${bot.name}`}
        title="New chat"
      >
        <Plus className="h-3.5 w-3.5" aria-hidden />
      </Button>
      <BotRowMenu
        name={bot.name}
        open={menuOpen}
        onOpenChange={setMenuOpen}
        className={ON_HOVER}
        busy={busy}
        onEditProfile={onEditBot && (() => onEditBot(bot))}
        onOpenMemory={onOpenMemory && (() => onOpenMemory(bot))}
        onOpenJournal={onOpenJournal && (() => onOpenJournal(bot))}
        onExport={onExportBot && (() => onExportBot(bot))}
        onArchive={own && onArchiveBot ? () => onArchiveBot(own) : undefined}
        onDelete={own && onDeleteBot ? () => onDeleteBot(own) : undefined}
      />
    </div>
  )
}

/** Only here: the chat beside works without this list, so its failure stays in the list. */
function ChatsFailed({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <div className="space-y-1.5 py-1">
      <p className="flex items-start gap-1.5 text-xs leading-relaxed text-loss">
        <AlertCircle className="mt-px h-3.5 w-3.5 shrink-0" aria-hidden />
        <span>{message}</span>
      </p>
      <Button type="button" variant="outline" size="sm" className="w-full" onClick={onRetry}>
        Try again
      </Button>
    </div>
  )
}

interface ChatListProps {
  chats: Conversation[]
  color: string | null
  activeId: number | null
  openingId: number | null
  busy: boolean
  onOpen: (id: number) => void
  onDelete: (conversation: Conversation) => void
}

/** The newest chats and the one on screen, the rest behind "Show all". */
function ChatList({ chats, activeId, openingId, ...row }: ChatListProps) {
  const [showAll, setShowAll] = useState(false)
  if (chats.length === 0) return <p className="px-2 py-1.5 text-xs text-text-3">No chats yet</p>
  const visible = chats.filter(
    (chat, index) => showAll || index < CHATS_SHOWN || chat.id === activeId
  )
  return (
    <>
      <ul className="space-y-0.5">
        {visible.map((conversation) => (
          <ChatRow
            key={conversation.id}
            conversation={conversation}
            active={conversation.id === activeId}
            opening={conversation.id === openingId}
            {...row}
          />
        ))}
      </ul>
      {chats.length > CHATS_SHOWN && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="w-full justify-start px-2.5 text-text-3"
          onClick={() => setShowAll((value) => !value)}
        >
          {showAll ? 'Show fewer' : `Show all (${chats.length})`}
        </Button>
      )}
    </>
  )
}

interface ChatRowProps extends Pick<ChatListProps, 'color' | 'busy' | 'onOpen' | 'onDelete'> {
  conversation: Conversation
  active: boolean
  opening: boolean
}

function ChatRow({ conversation, color, active, opening, busy, onOpen, onDelete }: ChatRowProps) {
  const label = titleOf(conversation)
  // text-3 on the current chat's pressed ground is under 4.5:1 at 12 px.
  const quiet = active ? 'text-text-2' : 'text-text-3'
  return (
    <li
      className={cn(
        'group relative flex items-center rounded-md transition-colors duration-120 motion-reduce:transition-none',
        active ? 'bg-pressed' : 'hover:bg-raised'
      )}
    >
      {active && <span className="absolute inset-y-0 left-0 w-0.5 bg-brand" aria-hidden />}
      <button
        type="button"
        onClick={() => onOpen(conversation.id)}
        disabled={busy}
        aria-current={active ? 'true' : undefined}
        title={`${label}\n${fullStamp(conversation.updated_at)}`}
        className="flex min-w-0 flex-1 flex-col items-start gap-1 rounded-md py-1.5 pr-9 pl-2.5 text-left focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-50 pointer-coarse:py-2.5 max-md:pr-12 md:pointer-coarse:pr-11"
      >
        <span
          className={cn(
            'w-full truncate text-sm leading-tight',
            active ? 'font-medium text-foreground' : 'text-text-2 group-hover:text-foreground'
          )}
        >
          {label}
        </span>
        <span className="flex items-center gap-2">
          {conversation.running ? (
            <RunningLine conversation={conversation} color={color} active={active} />
          ) : (
            <span className={cn('text-xs leading-none', quiet)}>
              {conversation.queued
                ? `${conversation.queued} queued`
                : formatRelative(conversation.updated_at)}
            </span>
          )}
          <TradingTag conversation={conversation} />
        </span>
      </button>
      <div className="absolute right-1 flex items-center">
        {opening ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin text-text-3" aria-hidden />
        ) : (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            className={cn(
              'size-7 text-text-3 hover:text-loss max-md:size-11 md:pointer-coarse:size-9',
              ON_HOVER
            )}
            onClick={() => onDelete(conversation)}
            disabled={busy}
            aria-label={`Delete ${label}`}
            title="Delete this conversation"
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden />
          </Button>
        )}
      </div>
    </li>
  )
}
