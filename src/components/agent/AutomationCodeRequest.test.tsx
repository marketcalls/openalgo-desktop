import { screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { ConfirmRequirement } from '@/api/agent'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { renderWithQuery } from '@/test/queryRender'
// What the server draws the card with, held to it by its own tests.
import cards from '../../../src-tauri/tests/fixtures/agent/routine_code_cards.json'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import { Message } from './Message'

function renderCard(args: Record<string, unknown>, tool = 'routine_code', missing: string[] = []) {
  const requirement: ConfirmRequirement = {
    id: 'req-1',
    tool_call_id: 'call-1',
    tool_name: tool,
    args,
    kind: 'confirmation',
    missing,
    reason: "OpenAlgo always asks before an automation's code is saved.",
  }
  const message = createAgentMessage('assistant', '', {
    pending: { runId: 'run-1', sessionId: 's', requirements: [requirement], paper: false },
  })
  renderWithQuery(<Message message={message} onConfirm={vi.fn()} />)
}

const approve = () => screen.getByRole('button', { name: 'Approve' })
const value = (label: string) => screen.getByText(label).nextElementSibling

/** The rows of a script on the card, as they stand there. */
function rows(title: RegExp): string[] {
  const block = screen.getByRole('region', { name: title })
  return within(block)
    .getAllByRole('listitem')
    .map((row) => row.querySelector('code')?.textContent ?? '')
}

const linesOf = (code: string) => code.replace(/\n$/, '').split('\n')

describe('the approval card for the code of an automation', () => {
  it('shows all of a new script, line by line, and what runs it', () => {
    const { shown } = cards.new
    renderCard(shown)

    expect(
      screen.getByText('Make the automation Above its average, which runs code')
    ).toBeInTheDocument()
    expect(rows(/^The whole code, 11 lines$/)).toEqual(linesOf(shown.code))
    expect(value('What runs')).toHaveTextContent(/^Code\. No AI runs\./)
    expect(value('Chart')).toHaveTextContent(/^NIFTY on NSE_INDEX, D bars$/)
    expect(value('Runs')).toHaveTextContent(/^Every day at 15:35 IST$/)
    expect(value('Time limit')).toHaveTextContent(/^60 seconds a run$/)
    expect(value('State')).toHaveTextContent(/^On\. It runs by itself once you approve this\.$/)
    expect(value('Orders')).toHaveTextContent(/it places no orders/)
    expect(screen.getByText(shown.task)).toBeInTheDocument()
    expect(approve()).toBeEnabled()
  })

  it('folds nothing away and says which line is longer than what shows', () => {
    renderCard(cards.new.shown)

    expect(
      screen.getByText('Line 11 is long and goes on over several rows. Read it to its end.')
    ).toBeInTheDocument()
    const last = screen.getByText(/NIFTY closed above its 20 bar average\./)
    expect(last).toHaveClass('whitespace-break-spaces', 'wrap-anywhere')
    expect(screen.queryByRole('button', { name: /show|more/i })).toBeNull()
  })

  it('a replaced script stands below the new one, with what else changes', () => {
    const { shown } = cards.replaces
    renderCard(shown)

    expect(
      screen.getByText('Replace the code of the automation Above its average (#1)')
    ).toBeInTheDocument()
    expect(rows(/^The whole new code/)).toEqual(linesOf(shown.code))
    expect(rows(/^The whole code it has now/)).toEqual(linesOf(shown.before.code))
    expect(value('Time limit')).toHaveTextContent('90 seconds a runNow: 60 seconds a run')
    expect(value('Chart')).toHaveTextContent(/^NIFTY on NSE_INDEX, D bars$/)
  })

  it('code that wakes the bot says so, with the task and what the bot may do', () => {
    renderCard(cards.check.shown)

    expect(value('What runs')).toHaveTextContent(
      /^Check then AI\. Its code runs first\. An alert of it on a new bar wakes the bot/
    )
    expect(value('When the bot is woken')).toHaveTextContent('It offers no orders.')
    expect(value('AI runs')).toHaveTextContent('At most 24 a day')
    expect(value('Web search')).toHaveTextContent('Off')
    expect(screen.getByText(cards.check.shown.task)).toBeInTheDocument()
  })

  it('a paused one says it stays so', () => {
    renderCard({ ...cards.new.shown, paused: true })
    expect(value('State')).toHaveTextContent('Paused. It runs once you turn it on.')
  })

  const { shown } = cards.new
  it.each([
    ['the code', { code: undefined }],
    ['all of the code', { code: '' }],
    ['the chart', { chart: undefined }],
    ['a part of the chart', { chart: { symbol: 'NIFTY', exchange: 'NSE_INDEX' } }],
    ['when it runs', { when: '' }],
    ['the time limit', { time_limit: undefined }],
    ['whether it is paused', { paused: undefined }],
    ['what it may do', { offers_orders: undefined }],
    ['a kind that has code', { kind: 'ai' }],
    ['the script it replaces', { routine: 1 }],
  ])('without %s there is no yes', (_, lost) => {
    renderCard({ ...shown, ...lost })

    expect(screen.getByText(/cannot be approved/)).toBeInTheDocument()
    expect(approve()).toBeDisabled()
  })

  it('without the task there is no yes to one that wakes the bot', () => {
    renderCard({ ...cards.check.shown, task: '' })
    expect(approve()).toBeDisabled()
  })

  it('what the server could not show is not approved', () => {
    renderCard(shown, 'routine_code', ['code'])
    expect(approve()).toBeDisabled()
  })

  it('one of code without a task can be resumed and deleted', () => {
    const { name, when, bot } = shown
    const plain = { routine: 7, name, when, bot, task: '', kind: 'code', ai_runs_per_day: 24 }
    renderCard({ ...plain, action: 'delete', offers_orders: false }, 'routine_delete')
    expect(screen.getByText('Delete the automation Above its average (#7)')).toBeInTheDocument()
    expect(approve()).toBeEnabled()
  })
})

it('a call this page has no card for cannot be approved', () => {
  renderCard({ symbol: 'NIFTY' }, 'a_tool_of_tomorrow')
  expect(screen.getByText(/cannot say here what this would do/)).toBeInTheDocument()
  expect(approve()).toBeDisabled()
})
