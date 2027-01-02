/**
 * The built-in bot, docked beside the chart.
 *
 * **There is no second chat implementation here.** The thread is
 * `useAgentStream` on `surface: 'chart'`, the turns are the same `Message`
 * component the `/agent` page renders and the box at the bottom is the same
 * `Composer`. What this file adds is the two things a chart panel needs and a
 * page does not: a context read off the terminal, and commands handed back to
 * it. Everything else it inherits, which is the point: a fix to how a tool call
 * or a code artifact renders lands on both surfaces at once.
 *
 * Five behaviours are worth stating, because each has an obvious wrong version:
 *
 * - **The context is read fresh at send time**, never captured at mount.
 *   `getChartContext` is called by the hook inside `send`, so an operator who
 *   loads a symbol, changes the interval and then asks "what do you make of
 *   this" is asking about what is on screen. A context captured when the panel
 *   opened would have the agent confidently analysing the instrument they used
 *   to be looking at.
 *
 * - **A chip fills the composer. It does not send.** They are starting points,
 *   not buttons, and the operator names the instrument or narrows the question
 *   before pressing send. It reuses the same prefill channel the answer's own
 *   controls use, so there is one way text gets into that box.
 *
 * - **Orders pause for approval here, exactly as on `/agent`.** The panel asks
 *   for trading only when the operator's own switch on the config page is on,
 *   and the backend ANDs that with the same switch again, so a session with
 *   trading off still gets no order tool in its schema. When it is on, an order
 *   request pauses the run and the same approval card the chat page renders
 *   appears in this thread; nothing reaches a broker until it is approved.
 *
 * - **Closing the panel does not end its chat.** The answer goes on, and an
 *   order it asks for waits, so the panel opens again on the chat it had, for
 *   as long as this window's page session lasts, and follows an answer still
 *   being written.
 *
 * - **The header is the bot's.** It draws the built-in bot's own look and name
 *   and opens the same settings panel `/agent` does, over this one. The chats
 *   begun here have their own list beside it.
 *
 * - **A chat begun here is one of the bot's chats.** `/agent` lists it with a
 *   Charts tag and goes on with it without the chart; a chat begun there opens
 *   there, because the panel asks only in its own.
 *
 * A narrow column is the constraint the layout answers to. The header carries
 * no instrument, because the pane toolbar beside it already does; the chips
 * wrap and step aside while a turn runs; and the tool timeline each turn
 * renders is already a single collapsed line before this panel touches it.
 */

import { useQuery } from '@tanstack/react-query'
import { AlertCircle, ExternalLink, Inbox as InboxIcon, SquarePen } from 'lucide-react'
import { Fragment, useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from 'react'
import { Link, useNavigate } from 'react-router'
import {
  agentErrorMessage,
  agentQueryKeys,
  type ConversationDetail,
  getConversation,
  getSettings,
  type ListConversationsParams,
  listConversations,
  type ReasoningEffort,
} from '@/api/agent'
import { AgentSetupGate, useAgentConfigured } from '@/components/agent/AgentSetupGate'
import { BotAvatar } from '@/components/agent/BotAvatar'
import { BotSidePanel } from '@/components/agent/bot-panel/BotSidePanel'
import { ChatCommandLevel } from '@/components/agent/ChatCommandLevel'
import { CheckBacks } from '@/components/agent/CheckBacks'
import { Composer, type ComposerTurn } from '@/components/agent/Composer'
import { ContextRing } from '@/components/agent/ContextRing'
import { sectionPath } from '@/components/agent/config/sections'
import { MemoryPanel } from '@/components/agent/MemoryPanel'
import { Message } from '@/components/agent/Message'
import { TimeStampLine } from '@/components/agent/MessageTime'
import { ModelPicker } from '@/components/agent/ModelPicker'
import { UsedInSession } from '@/components/agent/mcpApps/UsedInSession'
import { QueuedMessages } from '@/components/agent/QueuedMessages'
import { Watches } from '@/components/agent/Watches'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { type BacktestOnChart, BacktestOnChartContext } from '@/lib/agent/backtestOnChart'
import { useCheckBacks } from '@/lib/agent/checkBacks'
import { prefillComposer } from '@/lib/agent/composer'
import { type FollowUp, newestTurn } from '@/lib/agent/followUp'
import { hydrateMessages } from '@/lib/agent/hydrate'
import { INBOX_PATH, inboxLabel, useInbox } from '@/lib/agent/inbox'
import { useTurnBeat } from '@/lib/agent/mascot/useTurnBeat'
import type { MemoryBot } from '@/lib/agent/memory'
import type { PanelView } from '@/lib/agent/panelPages'
import { formatRelative } from '@/lib/agent/relativeTime'
import { useReportChannels } from '@/lib/agent/routines'
import { useAnsweredElsewhere } from '@/lib/agent/storedThread'
import type { AgentChartCommand } from '@/lib/agent/stream'
import { useStampedIds } from '@/lib/agent/timeStamps'
import { useAgentStream } from '@/lib/agent/useAgentStream'
import { useCardAnswer } from '@/lib/agent/useCardAnswer'
import { useChatBot } from '@/lib/agent/useChatBot'
import { useChatModel } from '@/lib/agent/useChatModel'
import { undoableFreshStart, useContextControls } from '@/lib/agent/useContextControls'
import { useFollowUps } from '@/lib/agent/useFollowUps'
import { useModelWindow } from '@/lib/agent/useModelWindow'
import { useStoredChat } from '@/lib/agent/useStoredChat'
import { usePinNewestQuestion } from '@/lib/agent/useThreadScroll'
import { useWatches } from '@/lib/agent/watches'
import type { ChartContext } from '@/lib/trading/chartContract'
import { ChromeIcon, lineStroke24 } from '@/lib/trading/glyphs'
import { cn } from '@/lib/utils'
import { PANEL_HEADER, PanelShell } from './panelShell'
import { COUNT, FOCUS, HELP, RULE } from './panels/panelStyles'

/** The header's icon controls: the app's ghost button at 28, in the secondary text colour. */
const HEADER_ICON = 'size-7 shrink-0 text-text-2 hover:bg-raised hover:text-foreground'

/**
 * The starting prompts, and deliberately four.
 *
 * Each is a thing the agent can actually do on the chart in front of the
 * operator rather than an index of everything it knows, and each is written as
 * the sentence a person would type. `fill` receives the live context so the
 * instrument and the interval are the ones on screen at the moment the chip is
 * pressed, which is also why the labels stay generic: a label naming a symbol
 * would go stale between renders, and the prompt cannot.
 */
const CHIPS: { label: string; fill: (context: ChartContext | null) => string }[] = [
  {
    label: 'Analyse this chart',
    fill: (context) =>
      context
        ? `Analyse the ${context.symbol} ${context.interval} chart: trend, structure and momentum.`
        : 'Analyse the chart I am looking at: trend, structure and momentum.',
  },
  {
    label: 'Draw demand and supply',
    fill: () => 'Draw the demand and supply zones on this chart.',
  },
  {
    label: 'Candlestick patterns',
    fill: () => 'Identify the candlestick patterns on this chart and mark them.',
  },
  {
    label: 'Read my drawings',
    fill: () => 'Look at the drawings I have made on this chart and tell me what you make of them.',
  },
]

const OPEN_FAILED =
  'Could not open the last chat. Close the panel and open it again to retry, or ask below to start a new one.'

const CHOSEN_FAILED = 'Could not open that chat. Choose it again, or ask below.'

const NOT_A_PANEL_CHAT = 'That chat was opened on the Agent page. Continue it there.'

/** The panel's own chats: the built-in bot's, opened beside the chart. */
const RECENT_CHATS: ListConversationsParams = {
  bot_id: 'builtin',
  opened_on: 'trading',
  limit: 20,
}

/** The bot panel lists every chat of the bot, as it does on `/agent`. */
const BOT_CHAT_SURFACES = ['chat', 'voice'] as const

/** Whether an order can be asked for here, in the words of the empty panel. */
function ordersLine(accountOn: boolean, botOn: boolean, botName: string): string {
  if (!accountOn) return 'Trading is off in the agent settings, so it places no orders.'
  if (!botOn) return `May place orders is off for ${botName}, so it places none.`
  return 'Orders you ask for wait for your approval here before they are placed.'
}

function isNotFound(cause: unknown): boolean {
  return (cause as { response?: { status?: number } } | null)?.response?.status === 404
}

/** The chat open in the panel, so closing and reopening the panel comes back to it. */
const OPEN_CHAT_KEY = 'oa-trading-agent-chat'

function readOpenChat(): number | null {
  try {
    const raw = window.sessionStorage.getItem(OPEN_CHAT_KEY)
    return raw && /^\d+$/.test(raw) ? Number(raw) : null
  } catch {
    return null
  }
}

function writeOpenChat(id: number | null): void {
  try {
    if (id === null) window.sessionStorage.removeItem(OPEN_CHAT_KEY)
    else window.sessionStorage.setItem(OPEN_CHAT_KEY, String(id))
  } catch {
    // Not remembered: the panel opens on an empty chat.
  }
}

/** The panel's recent chats, read only while the list is open. */
function RecentChats({
  conversationId,
  disabled,
  onOpen,
  onOpenOnAgentPage,
}: {
  conversationId: number | null
  disabled: boolean
  onOpen: (id: number) => void
  onOpenOnAgentPage: (id: number) => void
}) {
  const [open, setOpen] = useState(false)
  const recent = useQuery({
    queryKey: agentQueryKeys.conversations(RECENT_CHATS),
    queryFn: () => listConversations(RECENT_CHATS),
    enabled: open,
    staleTime: 0,
  })

  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className={cn(HEADER_ICON, 'data-[state=open]:bg-pressed')}
          disabled={disabled}
          aria-label="Recent chats"
          title="Recent chats"
        >
          <ChromeIcon id="recent" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-72 max-w-[calc(100vw-2rem)]">
        <DropdownMenuLabel className="text-xs font-normal text-text-3">
          Chats opened beside the chart
        </DropdownMenuLabel>
        {recent.isPending ? (
          <p className="px-2 py-1.5 text-xs text-text-3">Loading chats</p>
        ) : recent.isError ? (
          <p className="px-2 py-1.5 text-xs text-loss">
            {agentErrorMessage(recent.error, 'Could not load the chats')}
          </p>
        ) : (recent.data ?? []).length === 0 ? (
          <p className="px-2 py-1.5 text-xs text-text-3">
            No chats yet. Ask something below to start one.
          </p>
        ) : (
          (recent.data ?? []).map((chat) => (
            <DropdownMenuItem
              key={chat.id}
              onSelect={() => onOpen(chat.id)}
              aria-current={chat.id === conversationId ? 'true' : undefined}
              className="flex min-w-0 items-center gap-2 text-xs aria-[current=true]:bg-raised"
            >
              <span className="min-w-0 flex-1 truncate">{chat.title || 'New chat'}</span>
              <span className="shrink-0 font-mono text-xs text-text-3">
                {chat.running ? 'Answering' : formatRelative(chat.updated_at)}
              </span>
            </DropdownMenuItem>
          ))
        )}
        {conversationId !== null && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => onOpenOnAgentPage(conversationId)}>
              <ExternalLink className="size-3.5" strokeWidth={lineStroke24(14)} aria-hidden />
              Open this chat in the Agent page
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

export interface AgentPanelProps {
  /**
   * The chart as it currently is. Called at send time, so it must read the
   * terminal rather than close over a value.
   */
  getChartContext: () => ChartContext | null
  /** Applied by the terminal. Drawing, and clearing what it drew. */
  onChartCommand: (commands: AgentChartCommand[]) => void
  /**
   * The chart as a PNG, for the composer's "Attach chart screenshot".
   *
   * **This is why that menu item exists here and not on `/agent`.** The chat
   * page has no chart to photograph, and an item that opens a file dialog
   * instead would be lying about what it does. Resolved through the same
   * focused-pane lookup as the context, so the screenshot is of the chart the
   * question is about.
   */
  onCaptureChart?: () => Promise<File | null>
  /**
   * Put a backtest card's trades on the chart, as the chart's own backtest
   * does. Answers false when no chart took them.
   */
  onMarkBacktest?: (markers: readonly unknown[]) => boolean
  /** A stored conversation of this panel to open, as the Inbox's link asks; then `onOpened`. */
  openConversation?: number | null
  onOpened?: () => void
}

export function AgentPanel({
  getChartContext,
  onChartCommand,
  onCaptureChart,
  onMarkBacktest,
  openConversation = null,
  onOpened,
}: AgentPanelProps) {
  const { configured, loading } = useAgentConfigured()
  const onChart = useMemo<BacktestOnChart | null>(
    () => (onMarkBacktest ? { chart: getChartContext, mark: onMarkBacktest } : null),
    [getChartContext, onMarkBacktest]
  )
  const threadRef = useRef<HTMLDivElement>(null)
  const inboxCount = useInbox().view.count

  // Effort belongs to the question, so it is per turn and not remembered.
  const { listing, builtin: bot, modelId: botModelId } = useChatBot()
  const [view, setView] = useState<PanelView | null>(null)
  const [memoryOf, setMemoryOf] = useState<MemoryBot | null>(null)
  const model = useChatModel(botModelId)
  const [effort, setEffort] = useState<ReasoningEffort>('off')

  // The trading switch lives on the config page; the panel only reads it, and
  // shares the cache entry the chat page reads, so both agree.
  const navigate = useNavigate()
  const settings = useQuery({
    queryKey: agentQueryKeys.settings(),
    queryFn: getSettings,
    staleTime: 30_000,
  })
  const tradingEnabled = settings.data?.data.trading_enabled ?? false
  const canOrder = tradingEnabled && bot.may_trade
  const showUsage = settings.data?.data.show_usage ?? false
  const showToolCalls = settings.data?.data.show_tool_calls ?? false
  const colorBubble = settings.data?.data.color_user_bubbles ?? true

  const {
    messages,
    running,
    error,
    conversationId,
    send,
    stop,
    rejoin,
    isIdleIn,
    confirm,
    reset,
    setConversation,
    appendCompaction,
    removeCompaction,
  } = useAgentStream({
    surface: 'chart',
    modelId: model.modelId,
    reasoningEffort: effort === 'off' ? null : effort,
    // Asking is not the same as getting: the backend ANDs this with the
    // operator's own trading setting, and every order tool pauses the run for
    // the approval card below before anything reaches the broker.
    tradingEnabled,
    getChartContext,
    onChartCommand,
  })

  const { turnAsked, open: openModel, startNew: startNewModel, change: changeModel } = model
  const stamped = useStampedIds(messages)
  const turnTools = useMemo(() => messages.map((message) => message.tools), [messages])
  const context = useContextControls({
    conversationId,
    messages,
    running,
    modelId: model.modelId,
    modelWindow: useModelWindow(model.own ?? model.followed),
    onDivider: appendCompaction,
    onUndone: removeCompaction,
  })
  const compacting = context.compacting || context.startingFresh
  const undoable = undoableFreshStart(messages, running)
  const newest = newestTurn(messages)
  usePinNewestQuestion(threadRef, messages)

  const [openError, setOpenError] = useState<string | null>(null)
  const openStored = useStoredChat({ rejoin, isIdleIn, setConversation }, setOpenError)
  /** Counts what was put on screen, so a late read never replaces a question asked since. */
  const shown = useRef(0)
  useEffect(() => {
    if (conversationId !== null) writeOpenChat(conversationId)
  }, [conversationId])

  /** Put a stored chat on screen, and follow the answer it is still writing. */
  const showChat = useCallback(
    (id: number, { conversation, messages: stored, openRequests }: ConversationDetail) => {
      openModel(conversation.model_id ?? null)
      return openStored(id, hydrateMessages(stored, openRequests), conversation.running ?? false)
    },
    [openModel, openStored]
  )

  /**
   * Open a chat of the panel.
   *
   * @param chosen - The trader chose it, so its absence is said.
   * @param elsewhere - One opened on `/agent` opens there; otherwise it is said.
   */
  const openChat = useCallback(
    async (id: number, { chosen = true, elsewhere = false } = {}) => {
      shown.current += 1
      const mine = shown.current
      try {
        const detail = await getConversation(id)
        if (shown.current !== mine) return
        if (detail.conversation.opened_on !== 'trading') {
          if (elsewhere) {
            navigate(`/agent/c/${id}`)
            return
          }
          writeOpenChat(null)
          if (chosen) setOpenError(NOT_A_PANEL_CHAT)
          return
        }
        setOpenError(null)
        await showChat(id, detail)
      } catch (cause) {
        if (shown.current !== mine) return
        // Deleted since: an empty panel is the right answer. Any other failure
        // keeps the chat, so opening the panel again finds it.
        if (chosen) setOpenError(agentErrorMessage(cause, CHOSEN_FAILED))
        else if (isNotFound(cause)) writeOpenChat(null)
        else setOpenError(agentErrorMessage(cause, OPEN_FAILED))
      }
    },
    [navigate, showChat]
  )

  const restored = useRef(false)
  useEffect(() => {
    if (restored.current) return
    restored.current = true
    // A chat the address asks for is opened below, in place of the last one.
    if (openConversation !== null) return
    const id = readOpenChat()
    if (id !== null) void openChat(id, { chosen: false })
  }, [openChat, openConversation])

  const openAsked = useEffectEvent((id: number) => {
    onOpened?.()
    if (id !== conversationId) void openChat(id)
  })
  useEffect(() => {
    if (openConversation !== null) openAsked(openConversation)
  }, [openConversation])
  useAnsweredElsewhere({ conversationId, messages, running, reopen: showChat })

  const startChat = useCallback(() => {
    shown.current += 1
    writeOpenChat(null)
    setOpenError(null)
    startNewModel()
    reset()
  }, [reset, startNewModel])

  const checkBacks = useCheckBacks(conversationId)
  const watches = useWatches(conversationId)
  const reportChannels = useReportChannels()
  const followUps = useFollowUps({
    conversationId,
    running,
    messages,
    reopen: showChat,
    tradingEnabled,
    effort,
    surface: 'chart',
    getChartContext,
    followUpDefault: settings.data?.data.follow_up_default,
  })
  const { queue: waiting, onFollowUp } = followUps
  const { readAgain } = waiting

  /** The web-search switch as the last sent turn had it, for an answer picked on a card. */
  const lastWebSearch = useRef(true)
  const handleSend = useCallback(
    (text: string, turn: ComposerTurn) => {
      lastWebSearch.current = turn.webSearch
      shown.current += 1
      setOpenError(null)
      turnAsked()
      void send(text, turn).then((kept) => {
        if (kept) readAgain()
      })
    },
    [readAgain, send, turnAsked]
  )
  const handleFollowUp = useCallback(
    (text: string, turn: ComposerTurn, choice: FollowUp) => {
      lastWebSearch.current = turn.webSearch
      setOpenError(null)
      onFollowUp?.(text, turn, choice)
    },
    [onFollowUp]
  )
  const sendAnswer = useCallback(
    (text: string) => handleSend(text, { webSearch: lastWebSearch.current, attachments: [] }),
    [handleSend]
  )
  const handleAnswer = useCardAnswer(running, conversationId, sendAnswer)
  const handleStop = useCallback(() => void stop(), [stop])
  const handleConfirm = useCallback(
    (decisions: Record<string, boolean>) => void confirm(decisions),
    [confirm]
  )

  const beat = useTurnBeat(running, 'builtin', error !== null)
  const mascotState = running ? 'working' : 'idle'

  return (
    <PanelShell
      id="oa-panel-agent"
      label="Agent"
      storageKey="oa-trading-agent-width"
      defaultWidth={400}
    >
      {/* Header: what this is, and the way back to an empty thread. Its rule
          lands on the same line as every pane toolbar's.

          It deliberately does not name the instrument. The pane toolbar an inch
          to the left already does, and a second copy here would be one more
          thing to keep in step with a symbol the operator can change at any
          moment without saying anything to the agent. */}
      <div className={PANEL_HEADER}>
        <button
          type="button"
          onClick={() => setView((open) => (open ? null : { tab: 'details', pages: [] }))}
          aria-expanded={view !== null}
          title={`About ${bot.name}`}
          className={cn(
            'mr-auto flex min-w-0 items-center gap-1.5 rounded-md px-1 py-0.5',
            'transition-colors duration-120 hover:bg-raised motion-reduce:transition-none',
            FOCUS
          )}
        >
          <BotAvatar
            color={bot.color}
            faceColor={bot.face_color}
            shape={bot.shape}
            size={20}
            state={mascotState}
            beat={beat}
          />
          <span className="min-w-0 truncate text-sm font-medium text-foreground">{bot.name}</span>
        </button>
        <Button
          asChild
          variant="ghost"
          size="sm"
          className="h-7 shrink-0 gap-1 px-1.5 text-text-2 hover:bg-raised hover:text-foreground"
        >
          <Link to={INBOX_PATH} aria-label={inboxLabel(inboxCount)} title="Inbox">
            <InboxIcon className="size-4" strokeWidth={lineStroke24(16)} aria-hidden />
            {inboxCount > 0 ? <span className={COUNT}>{inboxCount}</span> : null}
          </Link>
        </Button>
        <UsedInSession turns={turnTools} className="text-text-2" />
        {(loading || configured) && (
          <RecentChats
            conversationId={conversationId}
            disabled={running}
            onOpen={(id) => void openChat(id)}
            onOpenOnAgentPage={(id) => navigate(`/agent/c/${id}`)}
          />
        )}
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className={HEADER_ICON}
          onClick={startChat}
          disabled={running || compacting || messages.length === 0}
          aria-label="Start a new conversation"
          title="New conversation"
        >
          <SquarePen className="size-4" strokeWidth={lineStroke24(16)} aria-hidden />
        </Button>
      </div>

      {!loading && !configured ? (
        <AgentSetupGate compact />
      ) : (
        <>
          {/* The one scrolling region. Positioned, because the pin reads
              offsetTop against it. */}
          <div
            ref={threadRef}
            className="relative min-h-0 flex-1 overflow-x-hidden overflow-y-auto"
          >
            {messages.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center gap-2 px-5 text-center">
                <BotAvatar
                  color={bot.color}
                  faceColor={bot.face_color}
                  shape={bot.shape}
                  size={40}
                />
                <p className="text-sm font-medium">Ask {bot.name} about this chart</p>
                <p className={HELP}>
                  It reads the symbol, interval and bars you are looking at, and it can mark up the
                  chart. {ordersLine(tradingEnabled, bot.may_trade, bot.name)}
                </p>
              </div>
            ) : (
              <div className="space-y-5 px-3 py-3">
                <BacktestOnChartContext.Provider value={onChart}>
                  {messages.map((message) => (
                    <Fragment key={message.id}>
                      {message.at !== null && stamped.has(message.id) && (
                        <TimeStampLine at={message.at} />
                      )}
                      <Message
                        message={message}
                        busy={running}
                        showUsage={showUsage}
                        showToolCalls={showToolCalls}
                        colorBubble={colorBubble}
                        conversationId={conversationId}
                        onConfirm={handleConfirm}
                        onAnswer={message === newest ? handleAnswer : undefined}
                        onUndoFreshStart={
                          message.id === undoable ? context.undoFreshStart : undefined
                        }
                        sandboxBot={bot.paper}
                        look={bot}
                      />
                    </Fragment>
                  ))}
                </BacktestOnChartContext.Provider>
                {/* Lets the newest question reach the top even when the answer
                    under it is a line long. */}
                <div className="h-[40vh]" aria-hidden />
              </div>
            )}
          </div>

          <div className={cn('shrink-0 space-y-2 border-t px-3 py-2.5', RULE)}>
            {(error || openError || model.error) && (
              <Alert variant="destructive" className="py-2">
                <AlertCircle className="size-4" aria-hidden />
                <AlertDescription className="text-xs">
                  {error || openError || model.error}
                </AlertDescription>
              </Alert>
            )}
            <CheckBacks
              items={checkBacks.items}
              error={checkBacks.error}
              botName={bot.name}
              onCancel={checkBacks.cancel}
              channels={reportChannels.channels}
              onSendTo={checkBacks.sendTo}
            />
            <Watches
              items={watches.items}
              error={watches.error}
              botName={bot.name}
              onCancel={watches.cancel}
              channels={reportChannels.channels}
              onSendTo={watches.sendTo}
            />
            {/* Above the box, and withheld while a turn runs: a chip that
                appeared under a streaming answer would move the composer down
                mid-read for a suggestion that cannot be acted on yet. */}
            {!running && (
              <div className="flex flex-wrap gap-1.5">
                {CHIPS.map((chip) => (
                  <button
                    key={chip.label}
                    type="button"
                    onClick={() => prefillComposer(chip.fill(getChartContext()))}
                    className={cn(
                      'h-6 rounded-md bg-raised px-2 text-xs leading-none text-text-2',
                      'transition-colors duration-120 hover:bg-pressed hover:text-foreground',
                      FOCUS
                    )}
                  >
                    {chip.label}
                  </button>
                ))}
              </div>
            )}
            <QueuedMessages
              items={waiting.items}
              running={running}
              canSteer={followUps.steers}
              waitsOnCard={followUps.waitsOnCard}
              botName={bot.name}
              error={waiting.error}
              onRemove={waiting.remove}
              onEdit={followUps.onEdit}
              onSteer={waiting.steer}
              onRestart={waiting.restart}
            />
            <Composer
              onSend={handleSend}
              onStop={handleStop}
              onFollowUp={onFollowUp ? handleFollowUp : undefined}
              steers={followUps.steers}
              followUpDefault={followUps.followUpDefault}
              running={running}
              disabled={compacting}
              onCommand={context.handleCommand}
              contextControl={<ContextRing controls={context} />}
              onShortcut={context.shortcut}
              botName={bot.name}
              placeholder={`Ask ${bot.name} about this chart`}
              // The row the picker shows, so the attach control and the turn
              // agree about which model has to read a file or a screenshot.
              modelId={model.own ?? model.followed}
              controls={
                <>
                  <ModelPicker
                    value={model.own}
                    onChange={(next) => changeModel(conversationId, next)}
                    effort={effort}
                    onEffortChange={setEffort}
                    follow={{ botName: bot.name, modelId: model.followed }}
                    onManage={() => navigate(sectionPath('models'))}
                    disabled={running || model.moving}
                  />
                  <ChatCommandLevel conversationId={conversationId} />
                </>
              }
              onCaptureChart={onCaptureChart}
              // An answer's Buy and Sell controls write an order request into
              // this box. Offered only while trading is on: a request the
              // panel can only refuse reads as a route to a trade.
              canOrder={canOrder}
            />
          </div>
        </>
      )}
      {view !== null && (
        <BotSidePanel
          covers
          bot={bot}
          builtinName={bot.name}
          toolkits={listing?.toolkits ?? []}
          surface={BOT_CHAT_SURFACES}
          activeId={conversationId}
          running={running}
          state={mascotState}
          view={view}
          onViewChange={setView}
          onClose={() => setView(null)}
          onOpenMemory={setMemoryOf}
          onSelectChat={(id) => void openChat(id, { elsewhere: true })}
          onNewChat={startChat}
          onDeleted={() => setView(null)}
        />
      )}
      <MemoryPanel
        open={memoryOf !== null}
        bot={memoryOf}
        onOpenChange={(open) => {
          if (!open) setMemoryOf(null)
        }}
      />
    </PanelShell>
  )
}
