import { describe, expect, it, vi } from 'vitest'
import { render, screen } from '@/test/test-utils'
import TelegramConfig from './TelegramConfig'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))

vi.mock('@/api/client', () => ({
  webClient: client,
  fetchCSRFToken: vi.fn(async () => 'test-csrf-token'),
}))

describe('the Telegram setup steps', () => {
  // Start Bot is on the Telegram Bot page; the dashboard has no such button.
  it('send the trader to the page that has Start Bot', async () => {
    client.get.mockResolvedValue({
      data: {
        status: 'success',
        data: { broadcast_enabled: true, rate_limit_per_minute: 10, is_active: false },
      },
    })
    render(<TelegramConfig />)
    expect(await screen.findByText(/Telegram Bot page and choose "Start Bot"/)).toBeInTheDocument()
    expect(document.body.textContent).not.toMatch(/from the dashboard/i)
  })
})
