import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { ConfirmRequirement } from '@/api/agent'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { renderWithQuery } from '@/test/queryRender'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import { Message } from './Message'

const GOLD = '- 2026-10-01 · Likes gold'

/** The card of one change, in a chat whose bot trades in the sandbox. */
function renderCard(args: Record<string, unknown>) {
  const onConfirm = vi.fn()
  const requirement: ConfirmRequirement = {
    id: 'req-1',
    tool_call_id: 'call-1',
    tool_name: 'memory_update',
    args,
    kind: 'confirmation',
    missing: [],
  }
  const message = createAgentMessage('assistant', '', {
    pending: { runId: 'run-1', sessionId: 's', requirements: [requirement], paper: true },
  })
  renderWithQuery(<Message message={message} onConfirm={onConfirm} />)
  return onConfirm
}

const approve = () => screen.getByRole('button', { name: 'Approve' })

describe("the approval card for a change to a bot's memory", () => {
  it.each([
    [
      { keeps: 'Trades silver', goes: [], more: 0 },
      'Save to its memory',
      ['Saves:', 'Trades silver'],
    ],
    [
      { keeps: 'Trades silver', until: '2026-12-31', goes: [GOLD], more: 0 },
      'Replace an entry in its memory',
      ['Saves, until 2026-12-31:', 'Trades silver', 'Goes:', GOLD],
    ],
    [{ goes: [GOLD], more: 0 }, 'Remove an entry from its memory', ['Goes:', GOLD]],
    [
      { forgets: 'gold', goes: [GOLD], more: 51 },
      'Forget "gold", in its memory and in searches of past chats',
      [GOLD, 'and 51 more'],
    ],
  ])('shows what is stored and what goes (%#)', async (args, headline, shown) => {
    const user = userEvent.setup()
    const onConfirm = renderCard(args)

    const card = screen.getByText(headline).closest('li') as HTMLElement
    for (const text of shown) expect(within(card).getByText(text)).toBeInTheDocument()
    expect(within(card).getByText(/which may have asked for this/)).toBeInTheDocument()
    expect(screen.queryByText(/trades in the sandbox/)).toBeNull()

    await user.click(approve())
    expect(onConfirm).toHaveBeenCalledWith({ 'req-1': true })
  })

  it('cannot be approved when what would change did not arrive', () => {
    renderCard({})
    expect(screen.getByText(/did not arrive, so it cannot be approved/)).toBeInTheDocument()
    expect(approve()).toBeDisabled()
  })
})
