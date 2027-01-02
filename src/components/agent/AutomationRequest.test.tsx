import { screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { ConfirmRequirement } from '@/api/agent'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { renderWithQuery } from '@/test/queryRender'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import { Message } from './Message'

const OPEN = {
  routine: 7,
  name: 'Open check',
  bot: 'Desk',
  when: 'Every weekday at 09:20 IST',
  task: 'Look at NIFTY.',
  ai_runs_per_day: 24,
  offers_orders: false,
  web_search: false,
}

/** The card of one call, as the chat draws it. */
function renderCard(tool: string, args: Record<string, unknown>, missing: string[] = []) {
  const requirement: ConfirmRequirement = {
    id: 'req-1',
    tool_call_id: 'call-1',
    tool_name: tool,
    args,
    kind: 'confirmation',
    missing,
    reason: 'Why you are asked.',
  }
  const message = createAgentMessage('assistant', '', {
    pending: { runId: 'run-1', sessionId: 's', requirements: [requirement], paper: false },
  })
  renderWithQuery(<Message message={message} onConfirm={vi.fn()} />)
}

const approve = () => screen.getByRole('button', { name: 'Approve' })

describe('the approval card for a change to an automation', () => {
  it.each([
    ['routine_manage', 'create', 'Make the automation Open check', null],
    ['routine_manage', 'pause', 'Pause the automation Open check (#7)', /until it is resumed/],
    ['routine_resume', 'resume', 'Resume the automation Open check (#7)', /runs by itself again/],
    ['routine_delete', 'delete', 'Delete the automation Open check (#7)', /cannot be undone/],
  ])('%s %s says what it does and shows the automation', (tool, action, headline, then) => {
    renderCard(tool, { ...OPEN, action })

    expect(screen.getByText(headline)).toBeInTheDocument()
    expect(screen.getByText(/Why you are asked\./)).toBeInTheDocument()
    if (then) expect(screen.getByText(then)).toBeInTheDocument()
    for (const shown of [
      'Desk',
      OPEN.when,
      OPEN.task,
      'At most 24 a day',
      'It offers no orders.',
    ]) {
      expect(screen.getByText(shown)).toBeInTheDocument()
    }
    expect(screen.queryByText(/real orders|placed with your broker/i)).toBeNull()
    expect(screen.queryByText(/^Reports/)).toBeNull()
    expect(approve()).toBeEnabled()
  })

  it('says of one that trades on its own that nobody is asked', () => {
    renderCard('routine_resume', {
      ...OPEN,
      action: 'resume',
      offers_orders: true,
      trades_alone: true,
    })

    expect(screen.getByText(/It trades on its own: .* without asking you/)).toBeInTheDocument()
    expect(screen.queryByText(/waits for you to approve it/)).toBeNull()
  })

  it('a change shows what it has now beside what it would have', () => {
    renderCard('routine_manage', {
      ...OPEN,
      action: 'change',
      name: 'Close check',
      when: 'Every 15 minutes',
      task: 'Look at SBIN.',
      before: { name: OPEN.name, when: OPEN.when, task: OPEN.task, ai_runs_per_day: 10 },
    })

    expect(screen.getByText('Change the automation Open check (#7)')).toBeInTheDocument()
    for (const shown of [
      'Close check',
      'Now: Open check',
      'Every 15 minutes',
      `Now: ${OPEN.when}`,
      'Now: At most 10 a day',
      'Look at SBIN.',
      OPEN.task,
    ]) {
      expect(screen.getByText(shown)).toBeInTheDocument()
    }
    expect(screen.getByText(/new task/)).toBeInTheDocument()
  })

  it('one whose reports go elsewhere says where, and what of it changes', () => {
    const { name, when, task } = OPEN
    renderCard('routine_manage', {
      ...OPEN,
      action: 'change',
      task: 'List my holdings.',
      reports_into: 'Its results chat',
      also_sends_to: 'Telegram and Slack',
      before: { name, when, task, ai_runs_per_day: 24 },
    })

    const value = (label: string) => screen.getByText(label).nextElementSibling
    expect(value('Reports go to')).toHaveTextContent("Its results chatNow: The bot's chat")
    expect(value('Reports also go to')).toHaveTextContent(/^Telegram and Slack$/)
  })

  it('one that watches a page names the page', () => {
    renderCard('routine_manage', { ...OPEN, action: 'create', watches: 'https://example.com/a' })

    expect(screen.getByText('Reads first')).toBeInTheDocument()
    expect(
      screen.getByText('https://example.com/a. The bot is asked only when it changed.')
    ).toBeInTheDocument()
  })

  it('one that may offer orders says that each waits for the trader', () => {
    renderCard('routine_resume', { ...OPEN, action: 'resume', offers_orders: true })

    expect(
      screen.getByText('It may offer you orders. Each one waits for you to approve it.')
    ).toBeInTheDocument()
  })

  it.each([
    ['one that is not there', { routine: 7 }, ['routine'], /Automation #7 is not there/],
    ['one without its task', { ...OPEN, action: 'delete', task: '' }, [], /did not arrive/],
    ['a change without what it has now', { ...OPEN, action: 'change' }, [], /cannot be approved/],
    ['a new one that did not arrive', { action: 'create' }, [], /did not arrive/],
  ])('%s cannot be approved', (_, args, missing, why) => {
    renderCard('routine_delete', args, missing)

    expect(screen.getByText(why)).toBeInTheDocument()
    expect(screen.queryByText(/Some details did not arrive/)).toBeNull()
    expect(approve()).toBeDisabled()
  })
})
