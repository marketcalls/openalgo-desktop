import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ConfirmRequirement } from '@/api/agent'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { renderWithQuery } from '@/test/queryRender'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import { Message } from './Message'

/** As the server draws it: the arguments are the text that is sent. */
const SENDS = [
  '{',
  '  "body": "Range bound until expiry",',
  '  "id": 12345678901234567890,',
  '  "title": "Nifty view"',
  '}',
].join('\n')
const ARGS = {
  server: 'acme',
  title: 'Acme research',
  tool: 'save_note',
  arguments: SENDS,
  characters: 12345,
  deletes: false,
}

function request(overrides: Partial<ConfirmRequirement> = {}): ConfirmRequirement {
  return {
    id: 'req-1',
    tool_call_id: 'call-1',
    tool_name: 'request_mcp_action',
    args: ARGS,
    kind: 'confirmation',
    missing: [],
    reason: 'You have not allowed this tool, so it asks you first.',
    ...overrides,
  }
}

function renderPending(requirements: ConfirmRequirement[], paper = false) {
  const onConfirm = vi.fn()
  const message = createAgentMessage('assistant', '', {
    pending: { runId: 'run-1', sessionId: 'session-1', requirements, paper },
  })
  renderWithQuery(<Message message={message} onConfirm={onConfirm} />)
  return onConfirm
}

const approve = () => screen.getByRole('button', { name: 'Approve' })

beforeEach(() => client.get.mockReset())

describe('the approval card for a request to a connector', () => {
  it('names the connector, the tool and why, and shows the exact text that is sent', () => {
    renderPending([request()])

    const card = screen.getByText('Send a request to Acme research').closest('li') as HTMLElement
    expect(within(card).getByText('save_note')).toBeInTheDocument()
    expect(within(card).getByText('(acme)')).toBeInTheDocument()
    expect(within(card).getByText(/You have not allowed this tool/)).toBeInTheDocument()
    expect(card.querySelector('pre')?.textContent).toBe(SENDS)
    expect(within(card).getByText('12,345 characters')).toBeInTheDocument()
    expect(within(card).queryByText(/delete or overwrite/)).toBeNull()
    expect(client.get).not.toHaveBeenCalled()
  })

  it('opens a long request to its last line', async () => {
    const user = userEvent.setup()
    const long = Array.from({ length: 40 }, (_, line) => `line ${line}`).join('\n')
    renderPending([request({ args: { ...ARGS, arguments: long } })])

    const shown = document.querySelector('pre') as HTMLElement
    expect(shown.textContent).toBe(long)
    await user.click(screen.getByRole('button', { name: 'Show all 40 lines' }))
    expect(shown.className).toContain('overflow-auto')
  })

  it('draws a call that is too long to send unasked the same way', () => {
    renderPending([request({ tool_name: 'call_mcp_tool' })])
    expect(screen.getByText('Send a request to Acme research')).toBeInTheDocument()
    expect(document.querySelector('pre')?.textContent).toBe(SENDS)
    expect(approve()).toBeEnabled()
  })

  it('marks a tool its service says can delete or overwrite', () => {
    renderPending([request({ args: { ...ARGS, deletes: true } })])
    expect(screen.getByText(/can delete or overwrite what the service holds/)).toBeInTheDocument()
  })

  it('approves or rejects through the decision every card has', async () => {
    const user = userEvent.setup()
    const onConfirm = renderPending([request()])

    await user.click(approve())
    expect(onConfirm).toHaveBeenLastCalledWith({ 'req-1': true })
    await user.click(screen.getByRole('button', { name: 'Reject' }))
    expect(onConfirm).toHaveBeenLastCalledWith({ 'req-1': false })
  })

  it.each(['server', 'title', 'tool', 'arguments'])(
    'cannot be approved when its %s did not arrive',
    (field) => {
      renderPending([request({ args: { ...ARGS, [field]: undefined } })])
      expect(approve()).toBeDisabled()
      expect(screen.getByText(/What would be sent did not arrive/)).toBeInTheDocument()
    }
  )

  it('does not say of a sandbox bot that the request goes to the sandbox', () => {
    renderPending([request()], true)
    expect(screen.queryByText(/This bot trades in the sandbox/)).toBeNull()
  })

  it('leaves the card of an order as it was', () => {
    renderPending([
      request({ tool_name: 'place_order', args: { symbol: 'SBIN', quantity: 1 }, reason: '' }),
    ])
    expect(screen.queryByText(/Send a request to/)).toBeNull()
  })
})
