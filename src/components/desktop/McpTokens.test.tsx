import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { McpToken } from '@/lib/desktop'
import { checkA11y } from '@/test/a11y-utils'
import { render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import { McpTokens } from './McpTokens'

const desktop = vi.hoisted(() => ({
  fetchMcpTokens: vi.fn(),
  createMcpToken: vi.fn(),
  revokeMcpToken: vi.fn(),
}))

vi.mock('@/lib/desktop', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/desktop')>()),
  ...desktop,
}))
vi.mock('@/utils/toast', () => ({ showToast: { success: vi.fn(), error: vi.fn() } }))

const LISTED: McpToken = {
  id: 4,
  name: 'Claude Desktop',
  scope: 'read_write',
  token_prefix: 'oamcp_1a2b',
  created_at: '2026-12-20 09:00:00',
  last_used_at: null,
}

const CREATED = {
  token: 'oamcp_new_token',
  client_config: {
    executable: '/Applications/OpenAlgo.app',
    server_url: 'http://127.0.0.1:5000',
    mcp_url: 'http://127.0.0.1:5000/mcp',
    claude_desktop: { mcpServers: { openalgo: {} } },
    claude_code: 'claude mcp add openalgo',
    claude_code_note: 'Paste the token when asked.',
  },
}

beforeEach(() => {
  desktop.fetchMcpTokens.mockResolvedValue([LISTED])
  desktop.createMcpToken.mockResolvedValue(CREATED)
  desktop.revokeMcpToken.mockResolvedValue(undefined)
})

afterEach(() => {
  vi.clearAllMocks()
})

describe('AI client tokens', () => {
  it('lists each token with what it may do, and revokes the one pressed', async () => {
    const { container } = render(<McpTokens />)
    const row = (await screen.findByText('Claude Desktop')).closest('li') as HTMLElement
    expect(within(row).getByText('Read and place orders')).toBeInTheDocument()
    expect(within(row).getByText('Not used yet')).toBeInTheDocument()
    await checkA11y(container)

    await userEvent.click(within(row).getByRole('button', { name: 'Revoke Claude Desktop' }))
    expect(desktop.revokeMcpToken).toHaveBeenCalledWith(4)
  })

  it('creates a token with the access chosen and shows it once, with its configuration', async () => {
    const { container } = render(<McpTokens />)
    await userEvent.selectOptions(screen.getByLabelText('Access'), 'read_write')
    await userEvent.click(screen.getByRole('button', { name: 'Create token' }))

    expect(desktop.createMcpToken).toHaveBeenCalledWith('Claude', 'read_write')
    const created = await screen.findByRole('region', { name: 'New token' })
    expect(created).toHaveTextContent('oamcp_new_token')
    expect(created).toHaveTextContent('claude mcp add openalgo')
    expect(created).toHaveTextContent('Paste the token when asked.')
    // Each block has its own copy button, told apart by name.
    expect(
      within(created)
        .getAllByRole('button', { name: /^Copy the / })
        .map((b) => b.getAttribute('aria-label'))
    ).toEqual([
      'Copy the token',
      'Copy the Claude Desktop configuration',
      'Copy the Claude Code command',
    ])
    await checkA11y(container)

    await userEvent.click(within(created).getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(screen.queryByText('oamcp_new_token')).toBeNull())
  })
})
