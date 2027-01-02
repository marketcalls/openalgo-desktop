/**
 * The chat list with each bot's chats under it (web #2626), while an answer is
 * being written (web #2604), and its search (web #2607).
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type {
  Bot,
  BuiltinBot,
  Conversation,
  InboxItem,
  ListConversationsParams,
  MessageHit,
  SearchMessagesParams,
} from '@/api/agent'
import { _resetLiveStatusForTests, putChatStep } from '@/lib/agent/liveStatus'
import { mascotFill } from '@/lib/agent/mascot/palette'
import { builtinBot, ownBot } from '@/test/botFixtures'
import { testSocket } from '@/test/fakeSocket'
import { AgentEvents } from './AgentEvents'
import { ConversationSidebar, type ConversationSidebarProps } from './ConversationSidebar'

vi.mock('@/components/socket/SocketProvider', async () => {
  const fake = await import('@/test/fakeSocket')
  return { useSocketContext: () => ({ socket: fake.testSocket, playAlertSound: () => {} }) }
})

function chat(id: number, title: string): Conversation {
  return {
    id,
    user_id: 'trader',
    title,
    surface: 'chat',
    agno_session_id: null,
    created_at: '2026-12-04T09:00:00+00:00',
    updated_at: '2026-12-04T09:05:00+00:00',
  }
}

function hit(conversationId: number, messageId: number, role: MessageHit['role']): MessageHit {
  return {
    conversation_id: conversationId,
    message_id: messageId,
    role,
    created_at: '2026-12-04T09:00:00Z',
    snippet: 'NIFTY closed at 24,500.',
    match_start: 0,
    match_length: 5,
    title: `Chat ${conversationId}`,
    bot_id: null,
    surface: 'chat',
  }
}

const OPTIONS_DESK: Bot = ownBot(7, {
  name: 'Options desk',
  color: 'amber',
  face_color: 'white',
  shape: 'star',
})
const deskChats = Array.from({ length: 8 }, (_, index) =>
  chat(100 + index, `Desk chat ${index + 1}`)
)
const shelf = {
  bots: [] as Bot[],
  desk: {} as Partial<Bot>,
  builtin: builtinBot() as BuiltinBot,
  updated: [] as Array<[number, unknown]>,
}

/** Chats of the built-in bot begun in the panel on the Charts page. */
let besideTheChart: Conversation[] = []

const answering = new Set<number>()
/** How many questions wait in a chat. */
const waiting = new Map<number, number>()
let asked: Array<ListConversationsParams | undefined> = []
let searched: SearchMessagesParams[] = []
let opened: Array<[number, number | undefined]> = []

let inbox: InboxItem[] = []
let found: MessageHit[] = []

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  getInbox: async () => ({ rows: inbox, count: inbox.length }),
  listBots: async () => ({
    bots: [{ ...OPTIONS_DESK, ...shelf.desk }, ...shelf.bots],
    builtin: shelf.builtin,
    toolkits: [],
  }),
  updateBot: async (id: number, values: Partial<Bot>) => {
    shelf.updated.push([id, values])
    shelf.bots = shelf.bots.map((bot) => (bot.id === id ? { ...bot, ...values } : bot))
    return shelf.bots.find((bot) => bot.id === id)
  },
  listConversations: async (params?: ListConversationsParams) => {
    asked.push(params)
    const rows =
      params?.bot_id === OPTIONS_DESK.id
        ? deskChats
        : [chat(1, 'Nifty outlook'), chat(2, 'Weekly straddle'), ...besideTheChart]
    return rows.map((row) => ({
      ...row,
      running: answering.has(row.id),
      queued: waiting.get(row.id) ?? 0,
    }))
  },
  searchMessages: async (params: SearchMessagesParams) => {
    searched.push(params)
    return found
  },
  getConversation: async (id: number, through?: number) => {
    opened.push([id, through])
    return { conversation: chat(id, `Chat ${id}`), messages: [], openRequests: [] }
  },
}))

beforeEach(() => {
  window.localStorage.setItem('oa-agent-sidebar-collapsed', '0')
  answering.clear()
  besideTheChart = []
  waiting.clear()
  testSocket.reset()
  _resetLiveStatusForTests()
  asked = []
  shelf.bots = []
  shelf.desk = {}
  shelf.builtin = builtinBot()
  shelf.updated = []
  searched = []
  opened = []
  inbox = []
  found = [hit(2, 21, 'assistant'), hit(1, 11, 'user')]
})

function renderSidebar(first: Partial<ConversationSidebarProps>) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const ui = (props: Partial<ConversationSidebarProps>) => (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ConversationSidebar activeId={null} onNewChat={vi.fn()} onSelect={vi.fn()} {...props} />
      </MemoryRouter>
    </QueryClientProvider>
  )
  const view = render(ui(first))
  return { rerender: (next: Partial<ConversationSidebarProps>) => view.rerender(ui(next)) }
}

describe('ConversationSidebar bots', () => {
  it('tags a chat opened beside the chart on the Charts page', async () => {
    besideTheChart = [{ ...chat(3, 'Levels on RELIANCE'), opened_on: 'trading' }]
    renderSidebar({})

    const trading = await screen.findByRole('button', { name: /^Levels on RELIANCE/ })
    expect(within(trading).getByText('Charts')).toBeInTheDocument()
    const typed = screen.getByRole('button', { name: /^Nifty outlook/ })
    expect(within(typed).queryByText('Charts')).toBeNull()
  })

  it("lists the built-in bot first with its chats open, and a bot's chats once it is opened", async () => {
    const user = userEvent.setup()
    renderSidebar({})

    const builtin = await screen.findByRole('button', { name: 'OpenAlgo' })
    const desk = screen.getByRole('button', { name: 'Options desk' })
    expect(builtin.compareDocumentPosition(desk) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(builtin).toHaveAttribute('aria-expanded', 'true')
    expect(desk).toHaveAttribute('aria-expanded', 'false')
    expect(await screen.findByRole('button', { name: /^Nifty outlook/ })).toBeInTheDocument()
    expect(asked.some((params) => params?.bot_id === OPTIONS_DESK.id)).toBe(false)

    await user.click(desk)

    expect(desk).toHaveAttribute('aria-expanded', 'true')
    expect(await screen.findByRole('button', { name: /^Desk chat 1/ })).toBeInTheDocument()
    expect(asked).toContainEqual({ surface: 'chat', bot_id: OPTIONS_DESK.id })
    expect(asked).toContainEqual({ surface: 'chat', bot_id: 'builtin' })
  })

  it("links to every bot's automations, the list open or folded", async () => {
    const user = userEvent.setup()
    renderSidebar({})

    const link = () => screen.getByRole('link', { name: 'Automations' })
    expect(link()).toHaveAttribute('href', '/agent/automations/all')
    await user.click(screen.getByRole('button', { name: 'Hide conversations' }))
    expect(link()).toHaveAttribute('href', '/agent/automations/all')
  })

  it('stays 256 px wide, as the sidebar was before the row', async () => {
    renderSidebar({})
    await screen.findByText('Nifty outlook')

    expect(screen.getByRole('complementary', { name: 'Conversations' })).toHaveClass('w-64')
  })

  it('holds the Search pill, then Inbox, Automations and New chat as icons, with no rows under them', async () => {
    renderSidebar({})
    await screen.findByText('Nifty outlook')

    const search = screen.getByRole('searchbox', { name: 'Search chats' })
    expect(search).toHaveAttribute('aria-keyshortcuts', 'Control+K Meta+K')
    expect(search).toHaveAttribute('title', 'Search chats (Ctrl+K)')
    const collapse = screen.getByRole('button', { name: 'Hide conversations' })
    const inboxIcon = screen.getByRole('button', { name: 'Inbox' })
    const automations = screen.getByRole('link', { name: 'Automations' })
    const newChat = screen.getByRole('button', { name: 'New chat' })
    const row = newChat.parentElement
    const inOrder = [collapse, search, inboxIcon, automations, newChat]
    for (const control of inOrder) expect(row?.contains(control)).toBe(true)
    for (const [index, control] of inOrder.slice(1).entries()) {
      const before = inOrder[index].compareDocumentPosition(control)
      expect(before & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    }
    for (const [icon, words] of [
      [inboxIcon, 'Inbox'],
      [automations, 'Automations'],
      [newChat, 'New chat'],
    ] as const) {
      expect(icon).toHaveTextContent(/^$/)
      expect(icon).toHaveAttribute('title', words)
      expect(icon).toHaveAttribute('data-variant', 'ghost')
      expect(screen.queryByText(words)).toBeNull()
    }
  })

  it('fills the Inbox icon while the Inbox is open', async () => {
    renderSidebar({})
    await screen.findByText('Nifty outlook')
    const icon = screen.getByRole('button', { name: 'Inbox' })
    expect(icon).toHaveAttribute('aria-expanded', 'false')

    await userEvent.click(icon)

    expect(await screen.findByRole('dialog', { name: 'Inbox' })).toBeInTheDocument()
    expect(icon).toHaveAttribute('aria-expanded', 'true')
    expect(icon).toHaveAttribute('data-variant', 'default')
  })

  it.each([false, true])(
    'starts a chat with the bot on screen from the New chat icon, the list folded: %s',
    async (folded) => {
      const onNewChat = vi.fn()
      renderSidebar({ activeBotId: OPTIONS_DESK.id, onNewChat })
      await screen.findByRole('button', { name: /^Desk chat 1/ })
      if (folded) await userEvent.click(screen.getByRole('button', { name: 'Hide conversations' }))

      await userEvent.click(screen.getByRole('button', { name: 'New chat' }))

      expect(onNewChat).toHaveBeenCalledWith(OPTIONS_DESK.id)
    }
  )

  it('shows six chats under a bot and the rest behind Show all', async () => {
    const user = userEvent.setup()
    renderSidebar({ activeBotId: OPTIONS_DESK.id })

    const section = await screen.findByRole('region', { name: 'Options desk' })
    await within(section).findByRole('button', { name: /^Desk chat 1/ })
    expect(within(section).queryByRole('button', { name: /^Desk chat 7/ })).toBeNull()

    await user.click(within(section).getByRole('button', { name: 'Show all (8)' }))

    expect(within(section).getByRole('button', { name: /^Desk chat 8/ })).toBeInTheDocument()
    expect(within(section).getByRole('button', { name: 'Show fewer' })).toBeInTheDocument()
  })

  it('keeps the open chat in view when it is past the first six', async () => {
    renderSidebar({ activeId: 107, activeBotId: OPTIONS_DESK.id })

    const section = await screen.findByRole('region', { name: 'Options desk' })
    const open = await within(section).findByRole('button', { name: /^Desk chat 8/ })
    expect(open).toHaveAttribute('aria-current', 'true')
    expect(within(section).queryByRole('button', { name: /^Desk chat 7/ })).toBeNull()
  })

  it("starts a chat with a bot from its row, and opens a bot's settings or a new bot's", async () => {
    const user = userEvent.setup()
    const handlers = { onNewChat: vi.fn(), onEditBot: vi.fn(), onCreateBot: vi.fn() }
    renderSidebar(handlers)

    await user.click(await screen.findByRole('button', { name: 'New chat with Options desk' }))
    expect(handlers.onNewChat).toHaveBeenLastCalledWith(OPTIONS_DESK.id)

    await user.click(screen.getByRole('button', { name: 'New chat with OpenAlgo' }))
    expect(handlers.onNewChat).toHaveBeenLastCalledWith(null)

    await user.click(screen.getByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Edit profile' }))
    expect(handlers.onEditBot).toHaveBeenLastCalledWith(OPTIONS_DESK)

    await user.click(screen.getByRole('button', { name: 'New bot' }))
    expect(handlers.onCreateBot).toHaveBeenCalledTimes(1)

    await user.click(screen.getByRole('button', { name: 'Actions for OpenAlgo' }))
    await user.click(screen.getByRole('menuitem', { name: 'Edit profile' }))
    expect(handlers.onEditBot).toHaveBeenLastCalledWith(builtinBot())
  })

  it("opens what a bot remembers from its row, the built-in bot's too", async () => {
    const user = userEvent.setup()
    const onOpenMemory = vi.fn()
    renderSidebar({ onOpenMemory })

    await user.click(await screen.findByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Memory' }))
    expect(onOpenMemory).toHaveBeenLastCalledWith(OPTIONS_DESK)

    await user.click(screen.getByRole('button', { name: 'Actions for OpenAlgo' }))
    await user.click(screen.getByRole('menuitem', { name: 'Memory' }))
    expect(onOpenMemory).toHaveBeenLastCalledWith(builtinBot())
  })

  it("opens a bot's journal from its row, the built-in bot's too", async () => {
    const user = userEvent.setup()
    const onOpenJournal = vi.fn()
    renderSidebar({ onOpenJournal })

    await user.click(await screen.findByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Journal' }))
    expect(onOpenJournal).toHaveBeenLastCalledWith(OPTIONS_DESK)

    await user.click(screen.getByRole('button', { name: 'Actions for OpenAlgo' }))
    await user.click(screen.getByRole('menuitem', { name: 'Journal' }))
    expect(onOpenJournal).toHaveBeenLastCalledWith(builtinBot())
  })

  it("exports a bot from its menu, the built-in bot's too", async () => {
    const user = userEvent.setup()
    const onExportBot = vi.fn()
    renderSidebar({ onExportBot })

    await user.click(await screen.findByRole('button', { name: 'Actions for Options desk' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Export' }))
    expect(onExportBot).toHaveBeenLastCalledWith(OPTIONS_DESK)

    await user.click(screen.getByRole('button', { name: 'Actions for OpenAlgo' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Export' }))
    expect(onExportBot).toHaveBeenLastCalledWith(builtinBot())
  })

  it("opens a bot's actions from its row with a right-click, and asks to delete it", async () => {
    const user = userEvent.setup()
    const onDeleteBot = vi.fn()
    const onArchiveBot = vi.fn()
    renderSidebar({ onDeleteBot, onArchiveBot, onEditBot: vi.fn() })

    const desk = await screen.findByRole('region', { name: 'Options desk' })
    await user.pointer({
      keys: '[MouseRight]',
      target: within(desk).getByRole('button', { name: 'Options desk' }),
    })
    const menu = await screen.findByRole('menu')
    expect(
      within(menu)
        .getAllByRole('menuitem')
        .map((item) => item.textContent)
    ).toEqual(['Edit profile', 'Archive', 'Delete'])
    await user.click(within(menu).getByRole('menuitem', { name: 'Delete' }))
    expect(onDeleteBot).toHaveBeenCalledWith(OPTIONS_DESK)

    const builtin = screen.getByRole('region', { name: 'OpenAlgo' })
    await user.click(within(builtin).getByRole('button', { name: 'Actions for OpenAlgo' }))
    expect(
      within(await screen.findByRole('menu'))
        .getAllByRole('menuitem')
        .map((item) => item.textContent)
    ).toEqual(['Edit profile'])
  })

  it('draws each bot in its own look, the built-in bot in the one it keeps', async () => {
    shelf.builtin = builtinBot({ color: 'purple', shape: 'star' })
    renderSidebar({})

    const desk = await screen.findByRole('button', { name: 'Options desk' })
    expect(desk.querySelector('[data-mascot-shape]')).toHaveAttribute('data-mascot-shape', 'star')
    const builtin = screen.getByRole('button', { name: 'OpenAlgo' })
    expect(builtin.querySelector('[data-mascot-shape]')).toHaveAttribute(
      'data-mascot-shape',
      'star'
    )
  })

  it('draws the built-in bot as the green hexagon on a new install', async () => {
    renderSidebar({})

    const builtin = await screen.findByRole('button', { name: 'OpenAlgo' })
    expect(builtin.querySelector('[data-mascot-shape]')).toHaveAttribute(
      'data-mascot-shape',
      'hexagon'
    )
  })

  it('keeps an archived bot out of the list, and restores it or asks to delete it from Archived bots', async () => {
    shelf.bots = [{ ...OPTIONS_DESK, id: 9, name: 'Old desk', archived: true }]
    const user = userEvent.setup()
    const onDeleteBot = vi.fn()
    const onArchiveBot = vi.fn()
    renderSidebar({ onDeleteBot, onArchiveBot })

    await user.click(await screen.findByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Archive' }))
    expect(onArchiveBot).toHaveBeenCalledWith(OPTIONS_DESK)

    expect(screen.queryByRole('region', { name: 'Old desk' })).toBeNull()
    await user.click(screen.getByRole('button', { name: '1 archived' }))
    let archived = screen.getByRole('dialog', { name: 'Archived bots' })
    await user.click(within(archived).getByRole('button', { name: 'Delete Old desk' }))
    expect(onDeleteBot).toHaveBeenCalledWith(expect.objectContaining({ id: 9 }))
    expect(screen.queryByRole('dialog', { name: 'Archived bots' })).toBeNull()

    await user.click(screen.getByRole('button', { name: '1 archived' }))
    archived = screen.getByRole('dialog', { name: 'Archived bots' })
    await user.click(within(archived).getByRole('button', { name: 'Restore Old desk' }))

    await waitFor(() => expect(shelf.updated).toEqual([[9, { archived: false }]]))
    expect(await screen.findByRole('region', { name: 'Old desk' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '1 archived' })).toBeNull()
  })

  it('disables every bot action while work runs that leaving would lose', async () => {
    const user = userEvent.setup()
    renderSidebar({
      busy: true,
      onCreateBot: vi.fn(),
      onEditBot: vi.fn(),
      onDeleteBot: vi.fn(),
    })

    expect(await screen.findByRole('button', { name: 'New chat with Options desk' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'New chat' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'New bot' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: 'Actions for Options desk' }))
    expect(screen.getByRole('menuitem', { name: 'Edit profile' })).toHaveAttribute(
      'aria-disabled',
      'true'
    )
    expect(screen.getByRole('menuitem', { name: 'Delete' })).toHaveAttribute(
      'aria-disabled',
      'true'
    )
  })
})

describe('ConversationSidebar answering', () => {
  it('shows a bot, what waits in its chat and what it does there together, as each event arrives', async () => {
    answering.add(100)
    render(
      <QueryClientProvider client={new QueryClient()}>
        <AgentEvents />
        <MemoryRouter>
          <ConversationSidebar activeId={1} onNewChat={vi.fn()} onSelect={vi.fn()} />
        </MemoryRouter>
      </QueryClientProvider>
    )
    await userEvent.click(await screen.findByRole('button', { name: 'Options desk' }))
    await screen.findByRole('button', { name: /^Desk chat 1/ })

    shelf.desk = { name: 'Spreads desk', color: 'blue' }
    waiting.set(100, 2)
    waiting.set(101, 1)
    act(() => {
      testSocket.push('agent_bots', {})
      testSocket.push('agent_queue', { conversation_id: 100 })
      testSocket.push('agent_status', { conversation_id: 100, step: 'prices' })
    })

    const desk = await screen.findByRole('region', { name: 'Spreads desk' })
    const row = within(desk).getByRole('button', { name: /^Desk chat 1/ })
    expect(await within(row).findByText('Checking prices · 2 queued')).toBeInTheDocument()
    expect(within(row).getByTestId('working-dots').firstElementChild).toHaveStyle({
      backgroundColor: mascotFill('blue'),
    })
    expect(within(desk).getByRole('button', { name: /^Desk chat 2/ })).toHaveTextContent('1 queued')
  })

  it('says what is being done in a running chat, in plain words', async () => {
    answering.add(2)
    renderSidebar({ activeId: 1 })
    const answeringRow = await screen.findByRole('button', { name: /^Weekly straddle/ })

    act(() => putChatStep(2, 'prices'))

    expect(await within(answeringRow).findByText('Checking prices')).toBeInTheDocument()
  })

  it('leaves every chat to use while the one on screen answers, and marks those answering', async () => {
    answering.add(2)
    renderSidebar({ activeId: 1, answering: true })

    const answeringRow = await screen.findByRole('button', { name: /^Weekly straddle/ })
    expect(answeringRow).toBeEnabled()
    expect(within(answeringRow).getByText('Thinking')).toBeInTheDocument()
    expect(within(answeringRow).getByTestId('working-dots')).toBeInTheDocument()
    expect(
      within(screen.getByRole('button', { name: /^Nifty outlook/ })).queryByTestId('working-dots')
    ).toBeNull()
    expect(screen.getByRole('button', { name: 'New chat' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Delete Weekly straddle' })).toBeEnabled()
  })

  it('holds every way out of the chat while leaving would lose something', async () => {
    renderSidebar({ activeId: 1, busy: true })

    expect(await screen.findByRole('button', { name: /^Weekly straddle/ })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'New chat' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Delete Weekly straddle' })).toBeDisabled()
  })

  it('reads the chats again as the chat on screen starts and stops answering', async () => {
    const { rerender } = renderSidebar({ activeId: 1 })
    await screen.findByRole('button', { name: /^Nifty outlook/ })

    const before = asked.length
    rerender({ activeId: 1, answering: true })
    await waitFor(() => expect(asked.length).toBeGreaterThan(before))

    const during = asked.length
    rerender({ activeId: 1, answering: false })
    await waitFor(() => expect(asked.length).toBeGreaterThan(during))
  })
})

describe('ConversationSidebar Inbox', () => {
  const waits = {
    id: 1,
    bot_id: null,
    conversation_id: 8,
    kind: 'failed',
    origin: 'check_back',
    subject: 'Opening range',
    text: 'The model it used is gone.',
    card: {},
    created_at: '2026-12-04T09:00:00+00:00',
  } as unknown as InboxItem

  it.each(['0', '1'])(
    'counts what waits, open or folded (%s), and opens its chat',
    async (folded) => {
      window.localStorage.setItem('oa-agent-sidebar-collapsed', folded)
      inbox = [waits]
      const onSelect = vi.fn()
      renderSidebar({ onSelect })

      await userEvent.click(await screen.findByRole('button', { name: 'Inbox, 1 waiting on you' }))
      await userEvent.click(await screen.findByRole('button', { name: /Opening range/ }))
      await userEvent.click(screen.getByRole('button', { name: 'Open the chat' }))

      await waitFor(() => expect(onSelect).toHaveBeenCalled())
      expect(opened).toEqual([[8, undefined]])
      expect(screen.queryByRole('dialog')).toBeNull()
    }
  )
})

describe('ConversationSidebar search', () => {
  const box = () => screen.getByRole('searchbox', { name: 'Search chats' })
  const list = () => screen.findByRole('button', { name: /^Nifty outlook/ })

  it('shows the messages found in place of the chats, each with who wrote it', async () => {
    renderSidebar({ surface: ['chat', 'voice'] })
    await list()

    await userEvent.type(box(), 'nifty')

    const found = await screen.findByRole('region', { name: 'Messages found' })
    expect(within(found).getByText('Messages, 2')).toBeInTheDocument()
    expect(within(found).getAllByText('NIFTY')[0].tagName).toBe('MARK')
    expect(within(found).getByText('OpenAlgo:', { exact: false })).toBeInTheDocument()
    expect(within(found).getByText('You:', { exact: false })).toBeInTheDocument()
    expect(screen.queryByText('Nifty outlook')).toBeNull()
    expect(searched).toEqual([{ q: 'nifty', surface: ['chat', 'voice'], limit: 40 }])
  })

  it('says OpenAlgo wrote the message it started an answer with', async () => {
    found = [{ ...hit(1, 11, 'user'), origin: 'watch' }]
    renderSidebar({})
    await list()

    await userEvent.type(box(), 'nifty')

    const region = await screen.findByRole('region', { name: 'Messages found' })
    expect(within(region).getByText('OpenAlgo:', { exact: false })).toBeInTheDocument()
    expect(within(region).queryByText('You:', { exact: false })).toBeNull()
  })

  it('searches nothing for one letter, and Escape brings the chats back', async () => {
    renderSidebar({})
    await list()

    await userEvent.type(box(), 'n')
    expect(screen.getByText('Nifty outlook')).toBeInTheDocument()
    await userEvent.type(box(), 'i')
    await screen.findByRole('region', { name: 'Messages found' })
    await userEvent.keyboard('{Escape}')

    expect(box()).toHaveValue('')
    expect(box()).toHaveFocus()
    expect(await list()).toBeInTheDocument()
  })

  it('passes Escape on from an empty pill, which keeps its focus', async () => {
    const onKeyDown = vi.fn()
    window.addEventListener('keydown', onKeyDown)
    renderSidebar({})
    await list()

    await userEvent.click(box())
    await userEvent.keyboard('{Escape}')

    window.removeEventListener('keydown', onKeyDown)
    expect(onKeyDown.mock.calls[0][0].defaultPrevented).toBe(false)
    expect(box()).toHaveFocus()
  })

  it('opens another chat far enough back to show the message found', async () => {
    const onSelect = vi.fn()
    renderSidebar({ activeId: 5, onSelect })
    await userEvent.type(box(), 'nifty')

    await userEvent.click(await screen.findByRole('button', { name: /^Chat 2/ }))

    await waitFor(() => expect(onSelect).toHaveBeenCalled())
    expect(opened).toEqual([[2, 21]])
    expect([onSelect.mock.calls[0][0], onSelect.mock.calls[0][3]]).toEqual([2, 21])
    expect(box()).toHaveValue('')
  })

  it.each([
    [true, []],
    [false, [[1, 11]]],
  ])(
    'reads the chat on screen again only for a message it does not show: %s',
    async (onScreen, reads) => {
      const onFocusMessage = vi.fn(() => onScreen)
      const onSelect = vi.fn()
      renderSidebar({ activeId: 1, onFocusMessage, onSelect })
      await userEvent.type(box(), 'nifty')

      await userEvent.click(await screen.findByRole('button', { name: /^Chat 1/ }))

      expect(onFocusMessage).toHaveBeenCalledWith(11)
      await waitFor(() => expect(onSelect).toHaveBeenCalledTimes(reads.length))
      expect(opened).toEqual(reads)
    }
  )

  it('is reached by Ctrl+K and Cmd+K, from a hidden list too, and not by Ctrl+Shift+K', async () => {
    renderSidebar({})
    await list()

    await userEvent.keyboard('{Control>}{Shift>}K{/Shift}{/Control}')
    expect(box()).not.toHaveFocus()
    await userEvent.keyboard('{Meta>}k{/Meta}')
    expect(box()).toHaveFocus()

    await userEvent.click(screen.getByRole('button', { name: 'Hide conversations' }))
    expect(screen.queryByRole('searchbox')).toBeNull()
    await userEvent.keyboard('{Control>}k{/Control}')
    expect(box()).toHaveFocus()
  })

  it('opens from its icon while the list is hidden, and clears from its button', async () => {
    window.localStorage.setItem('oa-agent-sidebar-collapsed', '1')
    renderSidebar({})

    await userEvent.click(screen.getByRole('button', { name: 'Search chats' }))
    expect(box()).toHaveFocus()
    await userEvent.keyboard('nifty')
    await screen.findByRole('region', { name: 'Messages found' })
    await userEvent.click(screen.getByRole('button', { name: 'Clear the search' }))

    expect(box()).toHaveValue('')
    expect(box()).toHaveFocus()
  })
})
