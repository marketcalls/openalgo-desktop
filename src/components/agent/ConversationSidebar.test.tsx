/** The chat list while an answer is being written (web #2604). */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/api/agent'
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

const answering = new Set<number>()
let asked = 0

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listConversations: async () => {
    asked += 1
    return [chat(1, 'Nifty outlook'), chat(2, 'Weekly straddle')].map((row) => ({
      ...row,
      running: answering.has(row.id),
    }))
  },
}))

beforeEach(() => {
  window.localStorage.setItem('oa-agent-sidebar-collapsed', '0')
  answering.clear()
  asked = 0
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
  it('leaves every chat to use while the one on screen answers, and marks those answering', async () => {
    answering.add(2)
    renderSidebar({ activeId: 1, answering: true })

    const answeringRow = await screen.findByRole('button', { name: /^Weekly straddle/ })
    expect(answeringRow).toBeEnabled()
    expect(within(answeringRow).getByText('Answering')).toBeInTheDocument()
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
