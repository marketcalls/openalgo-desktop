/** The chat list while an answer is being written (web #2604), and its search (web #2607). */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Conversation, MessageHit, SearchMessagesParams } from '@/api/agent'
import { _resetLiveStatusForTests, putChatStep } from '@/lib/agent/liveStatus'
import { ConversationSidebar, type ConversationSidebarProps } from './ConversationSidebar'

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

const answering = new Set<number>()
let asked = 0
let searched: SearchMessagesParams[] = []
let opened: Array<[number, number | undefined]> = []

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listConversations: async () => {
    asked += 1
    return [chat(1, 'Nifty outlook'), chat(2, 'Weekly straddle')].map((row) => ({
      ...row,
      running: answering.has(row.id),
    }))
  },
  searchMessages: async (params: SearchMessagesParams) => {
    searched.push(params)
    return [hit(2, 21, 'assistant'), hit(1, 11, 'user')]
  },
  getConversation: async (id: number, through?: number) => {
    opened.push([id, through])
    return { conversation: chat(id, `Chat ${id}`), messages: [], openRequests: [] }
  },
}))

beforeEach(() => {
  window.localStorage.setItem('oa-agent-sidebar-collapsed', '0')
  answering.clear()
  asked = 0
  searched = []
  opened = []
})

function renderSidebar(first: Partial<ConversationSidebarProps>) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const ui = (props: Partial<ConversationSidebarProps>) => (
    <QueryClientProvider client={client}>
      <ConversationSidebar activeId={null} onNewChat={vi.fn()} onSelect={vi.fn()} {...props} />
    </QueryClientProvider>
  )
  const view = render(ui(first))
  return { rerender: (next: Partial<ConversationSidebarProps>) => view.rerender(ui(next)) }
}

describe('ConversationSidebar answering', () => {
  it('says what is being done in a running chat, in plain words', async () => {
    _resetLiveStatusForTests()
    answering.add(2)
    renderSidebar({ activeId: 1 })
    const answeringRow = await screen.findByRole('button', { name: /^Weekly straddle/ })

    act(() => putChatStep(2, 'prices'))

    expect(await within(answeringRow).findByText('Checking prices')).toBeInTheDocument()
    _resetLiveStatusForTests()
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

    const before = asked
    rerender({ activeId: 1, answering: true })
    await waitFor(() => expect(asked).toBeGreaterThan(before))

    const during = asked
    rerender({ activeId: 1, answering: false })
    await waitFor(() => expect(asked).toBeGreaterThan(during))
  })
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
