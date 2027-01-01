import { onlineManager, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ChatCommandLevel } from './ChatCommandLevel'

const client = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn() }))
const toast = vi.hoisted(() => ({ error: vi.fn() }))

vi.mock('@/api/client', () => ({
  webClient: client,
  fetchCSRFToken: vi.fn(async () => 'test-csrf-token'),
}))
vi.mock('@/utils/toast', () => ({ showToast: toast }))

const LEVEL = '/agent/api/commands/conversations/4/level'

function renderLevel(level: 'ask' | 'full' | null = null, conversationId: number | null = 4) {
  client.get.mockResolvedValue({
    data: {
      status: 'success',
      data: {
        conversation_id: 4,
        level,
        label: level === 'full' ? 'Full access' : 'Ask for approval',
        bot_level: 'ask',
        bot_label: 'Ask for approval',
      },
    },
  })
  client.put.mockResolvedValue({ data: { status: 'success', data: {} } })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <ChatCommandLevel conversationId={conversationId} />
    </QueryClientProvider>
  )
}

async function choose(name: string | RegExp) {
  await userEvent.click(await screen.findByRole('button', { name: /^Approval level in this chat/ }))
  await userEvent.click(await screen.findByRole('menuitemradio', { name }))
}

describe("a chat's approval level", () => {
  afterEach(() => onlineManager.setOnline(true))

  beforeEach(() => {
    client.get.mockReset()
    client.put.mockReset()
    toast.error.mockReset()
  })

  it('shows the level in words and sets one of its own', async () => {
    renderLevel()

    expect(
      await screen.findByRole('button', {
        name: 'Approval level in this chat: Ask for approval. Change',
      })
    ).toBeEnabled()
    await choose('Full access')

    expect(client.put).toHaveBeenCalledWith(LEVEL, { level: 'full' })
  })

  it('offers the two levels and following the bot, and no third', async () => {
    renderLevel()

    await userEvent.click(
      await screen.findByRole('button', { name: /^Approval level in this chat/ })
    )

    const offered = await screen.findAllByRole('menuitemradio')
    expect(offered.map((item) => item.textContent)).toEqual([
      'As the botAsk for approval',
      'Ask for approval',
      'Full access',
    ])
  })

  it('says orders keep their own approval at every level', async () => {
    renderLevel()

    await userEvent.click(
      await screen.findByRole('button', { name: /^Approval level in this chat/ })
    )

    expect(await screen.findByText('Orders keep their own approval at every level.')).toBeVisible()
  })

  it('sets the chat back to its bot with null', async () => {
    renderLevel('full')

    await choose(/^As the bot/)

    expect(client.put).toHaveBeenCalledWith(LEVEL, { level: null })
  })

  it('keeps the level it had when the change is refused, and says so', async () => {
    renderLevel()
    client.put.mockRejectedValue(new Error('Network down'))

    await choose('Full access')

    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        'Could not change the approval level of the chat you chose it in'
      )
    )
    expect(
      screen.getByRole('button', {
        name: 'Approval level in this chat: Ask for approval. Change',
      })
    ).toBeInTheDocument()
  })

  it('shows nothing before there is a chat', () => {
    renderLevel(null, null)

    expect(screen.queryByRole('button')).toBeNull()
    expect(client.get).not.toHaveBeenCalled()
  })

  it('goes to the chat it was chosen in, whatever chat is on screen by then', async () => {
    const levels: Record<string, 'ask' | 'full' | null> = { 4: null, 5: null }
    const chatOf = (path: string) => path.split('/').at(-2) ?? ''
    client.get.mockImplementation(async (path: string) => {
      const level = levels[chatOf(path)]
      const label = level === 'full' ? 'Full access' : 'Ask for approval'
      return {
        data: { data: { level, label, bot_level: 'ask', bot_label: 'Ask for approval' } },
      }
    })
    let arrives = () => {}
    client.put.mockImplementation(async (path: string, body: { level: 'full' }) => {
      await new Promise<void>((resolve) => {
        arrives = resolve
      })
      levels[chatOf(path)] = body.level
      return { data: {} }
    })
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const shown = (conversationId: number) => (
      <QueryClientProvider client={queryClient}>
        <ChatCommandLevel conversationId={conversationId} />
      </QueryClientProvider>
    )
    const { rerender } = render(shown(4))
    await choose('Full access')
    rerender(shown(5))

    const other = { name: 'Approval level in this chat: Ask for approval. Change' }
    expect(await screen.findByRole('button', other)).toBeEnabled()
    // Nothing read from the server again could put a wrong level right.
    client.get.mockReturnValue(new Promise(() => {}))
    await act(async () => arrives())

    expect(client.put.mock.calls).toEqual([[LEVEL, { level: 'full' }]])
    expect(levels).toEqual({ 4: 'full', 5: null })
    expect(screen.getByRole('button', other)).toBeEnabled()
    rerender(shown(4))
    expect(
      screen.getByRole('button', { name: 'Approval level in this chat: Full access. Change' })
    ).toBeEnabled()
  })

  it('is sent at once though the browser is offline', async () => {
    renderLevel()
    await screen.findByRole('button', { name: /^Approval level in this chat/ })
    onlineManager.setOnline(false)

    await choose('Full access')

    expect(client.put).toHaveBeenCalledWith(LEVEL, { level: 'full' })
  })
})
