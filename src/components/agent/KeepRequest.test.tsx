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
function renderCard(args: Record<string, unknown>, tool = 'memory_update') {
  const onConfirm = vi.fn()
  const requirement: ConfirmRequirement = {
    id: 'req-1',
    tool_call_id: 'call-1',
    tool_name: tool,
    args,
    kind: 'confirmation',
    missing: [],
    reason: 'This bot uses a skill you uploaded, so OpenAlgo asks before it keeps anything.',
  }
  const message = createAgentMessage('assistant', '', {
    pending: { runId: 'run-1', sessionId: 's', requirements: [requirement], paper: true },
  })
  renderWithQuery(<Message message={message} onConfirm={onConfirm} />)
  return onConfirm
}

const approve = () => screen.getByRole('button', { name: 'Approve' })

const SKILL = { description: 'Use when planning options', body: '- Show the spread' }
const WHOLE = 'Use when planning options\n\n- Show the spread'

describe('the approval card for a change to what a bot keeps', () => {
  it.each([
    ['memory_update', { keeps: 'Trades silver' }, 'Save to its memory', ['Trades silver'], []],
    [
      'memory_update',
      { keeps: 'Trades silver', until: '2026-12-31', goes: [GOLD], more: 0 },
      'Replace an entry in its memory',
      ['Trades silver', GOLD],
      [/new note, kept until 2026-12-31/, /text that goes/],
    ],
    ['memory_update', { goes: [GOLD] }, 'Remove an entry from its memory', [GOLD], []],
    [
      'memory_update',
      { forgets: 'gold', goes: [GOLD], more: 51 },
      'Forget "gold", in its memory and in searches of past chats',
      [GOLD],
      ['and 51 more'],
    ],
    [
      'skill_manage',
      { name: 'option-plan', after: SKILL },
      'Teach it the skill option-plan',
      [WHOLE],
      [/whole new skill, 3 lines/],
    ],
    [
      'skill_manage',
      { name: 'option-plan', before: SKILL, after: { ...SKILL, body: '- Show depth' } },
      'Change its skill option-plan',
      ['Use when planning options\n\n- Show depth', WHOLE],
      [/skill as it is now/],
    ],
    [
      'skill_manage',
      { name: 'option-plan', before: SKILL },
      'Delete its skill option-plan',
      [WHOLE],
      [/skill as it is now/],
    ],
  ])('shows what is stored and what goes (%s %#)', async (tool, args, headline, texts, says) => {
    const user = userEvent.setup()
    const onConfirm = renderCard(args, tool)

    const card = screen.getByText(headline).closest('li') as HTMLElement
    const shown = [...card.querySelectorAll('pre')].map((block) => block.textContent)
    expect(shown).toEqual(texts)
    for (const line of says) expect(within(card).getByText(line)).toBeInTheDocument()
    expect(
      within(card).getByText(/asks before it keeps anything. Every later chat with this bot/)
    ).toBeInTheDocument()
    expect(screen.queryByText(/trades in the sandbox/)).toBeNull()

    await user.click(approve())
    expect(onConfirm).toHaveBeenCalledWith({ 'req-1': true })
  })

  it.each([
    ['memory_update', {}],
    ['skill_manage', { name: 'option-plan' }],
    ['skill_manage', { name: 'option-plan', before: SKILL, after: { body: '- x' } }],
  ])('cannot be approved when what would change did not arrive (%s %#)', (tool, args) => {
    renderCard(args, tool)
    expect(screen.getByText(/did not arrive, so it cannot be approved/)).toBeInTheDocument()
    expect(approve()).toBeDisabled()
  })
})
