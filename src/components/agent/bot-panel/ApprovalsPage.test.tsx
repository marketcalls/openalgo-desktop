import { onlineManager, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApprovalsPage } from './ApprovalsPage'

const client = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn() }))

vi.mock('@/api/client', () => ({
  webClient: client,
  fetchCSRFToken: vi.fn(async () => 'test-csrf-token'),
}))

const ORDERS_KEPT =
  'Orders keep their own approval at every level: May place orders, the order limits and your approval of each one.'
const ROUTE = '/agent/api/commands/bots/3'

function settings(level: string) {
  return {
    approval_level: level,
    approval_label: level === 'full' ? 'Full access' : 'Ask for approval',
    orders_kept: ORDERS_KEPT,
    levels: [
      {
        level: 'ask',
        label: 'Ask for approval',
        approval_hint: 'Asks you before anything that changes something.',
      },
      {
        level: 'full',
        label: 'Full access',
        approval_hint: 'Saves run without a card.',
      },
    ],
  }
}

function renderPage(level: string) {
  client.get.mockResolvedValue({ data: { status: 'success', data: settings(level) } })
  client.put.mockResolvedValue({ data: { status: 'success', data: settings('full') } })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <ApprovalsPage bot={3} />
    </QueryClientProvider>
  )
}

describe("a bot's approval level page", () => {
  afterEach(() => onlineManager.setOnline(true))

  beforeEach(() => {
    client.get.mockReset()
    client.put.mockReset()
  })

  it('shows what each level means, and that orders keep their approval', async () => {
    renderPage('ask')

    expect(await screen.findByRole('radio', { name: 'Ask for approval' })).toBeChecked()
    expect(screen.getByRole('radio', { name: 'Full access' })).not.toBeChecked()
    expect(screen.getByText('Saves run without a card.')).toBeInTheDocument()
    expect(screen.getByText(ORDERS_KEPT)).toBeInTheDocument()
  })

  it('saves the level chosen for the bot and shows it', async () => {
    renderPage('ask')

    await userEvent.click(await screen.findByRole('radio', { name: 'Full access' }))

    await waitFor(() => expect(client.put).toHaveBeenCalledWith(ROUTE, { level: 'full' }))
    await waitFor(() => expect(screen.getByRole('radio', { name: 'Full access' })).toBeChecked())
  })

  it('reads a level it does not know as Ask for approval', async () => {
    renderPage('auto')

    expect(await screen.findByRole('radio', { name: 'Ask for approval' })).toBeChecked()
  })

  it('keeps the level it had when the change is refused, and says so', async () => {
    renderPage('ask')
    client.put.mockRejectedValue(new Error('Network down'))

    await userEvent.click(await screen.findByRole('radio', { name: 'Full access' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not save that change')
    expect(screen.getByRole('radio', { name: 'Ask for approval' })).toBeChecked()
  })

  it('is sent at once though the browser is offline', async () => {
    renderPage('full')
    const ask = await screen.findByRole('radio', { name: 'Ask for approval' })
    onlineManager.setOnline(false)

    await userEvent.click(ask)

    await waitFor(() => expect(client.put).toHaveBeenCalledWith(ROUTE, { level: 'ask' }))
  })
})
