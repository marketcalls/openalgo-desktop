import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { ConfirmRequirement } from '@/api/agent'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { renderWithQuery } from '@/test/queryRender'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import { Message } from './Message'

const SOURCE = `${Array.from({ length: 300 }, (_, line) => `value_${line} = ${line} // line ${line} of the study`).join('\n')}\n`
const HIDDEN =
  'The source holds an invisible character (U+202E on line 2), so it may not do what it seems to say. It is written out here, and it cannot be saved: reject this and ask for the source without it.'

function save(overrides: Partial<ConfirmRequirement> = {}): ConfirmRequirement {
  return {
    id: 'req-1',
    tool_call_id: 'call-1',
    tool_name: 'save_openscript',
    args: { filename: 'ema.oscript', replace: false, source: SOURCE, hidden: [] },
    kind: 'confirmation',
    missing: [],
    ...overrides,
  }
}

function renderPending(requirements: ConfirmRequirement[], onConfirm = vi.fn()) {
  const message = createAgentMessage('assistant', '', {
    pending: { runId: 'run-1', sessionId: 'session-1', requirements, paper: false },
  })
  renderWithQuery(<Message message={message} onConfirm={onConfirm} />)
  return onConfirm
}

function approve() {
  return screen.getByRole('button', { name: 'Approve' })
}

describe('the approval card for a save', () => {
  it('says why it is asked where the level alone would not ask', () => {
    const reason = 'This chat has read a web page, which may have asked for this.'
    renderPending([save({ reason })])
    const card = screen.getByText(reason).closest('li') as HTMLElement
    expect(within(card).getByText('Save the OpenScript study ema.oscript')).toBeInTheDocument()
  })

  it('holds the whole source, line by line, folded until the trader opens it', async () => {
    const user = userEvent.setup()
    expect(SOURCE.length).toBeGreaterThan(10_000)
    const onConfirm = renderPending([save()])

    const card = screen
      .getByText('Save the OpenScript study ema.oscript')
      .closest('li') as HTMLElement
    const code = card.querySelector('pre') as HTMLElement
    expect(code.textContent).toBe(SOURCE)
    expect(code.className).toContain('whitespace-pre-wrap')
    expect(within(card).getByText('The whole source, 300 lines:')).toBeInTheDocument()
    expect(within(card).getByText(/nothing compiles or runs it/)).toBeInTheDocument()

    const more = within(card).getByRole('button', { name: 'Show all 300 lines' })
    expect(more).toHaveAttribute('aria-expanded', 'false')
    expect(code.className).toContain('overflow-hidden')
    await user.click(more)
    expect(within(card).getByRole('button', { name: 'Show fewer lines' })).toHaveAttribute(
      'aria-expanded',
      'true'
    )
    expect(code.className).toContain('overflow-auto')

    await user.click(approve())
    expect(onConfirm).toHaveBeenLastCalledWith({ 'req-1': true })
  })

  it('says what it cannot show and cannot be approved', () => {
    renderPending([
      save({
        args: {
          filename: 'ema.oscript',
          replace: false,
          source: 'a = 1\nb = 2 <U+202E>// hidden\n',
          hidden: [HIDDEN],
        },
        missing: ['source'],
      }),
    ])

    expect(screen.getByText(HIDDEN)).toBeInTheDocument()
    expect(screen.getByText(/b = 2 <U\+202E>/)).toBeInTheDocument()
    expect(screen.queryByText(/did not arrive/)).toBeNull()
    expect(approve()).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Reject' })).toBeEnabled()
  })

  it('cannot be approved when its text did not arrive whole', () => {
    // A card an earlier version stored: the source cut at 2,000 characters.
    renderPending([
      save({ args: { filename: 'ema', source: 'plot(close)... [truncated, 9000 characters]' } }),
    ])
    expect(screen.getByText(/^Part of it did not arrive/)).toBeInTheDocument()
    expect(approve()).toBeDisabled()
  })

  it('shows a short source with nothing to unfold', () => {
    renderPending([
      save({
        args: { filename: 'x.oscript', replace: false, source: 'plot(close)\n', hidden: [] },
      }),
    ])
    expect(screen.getByText('The whole source, 1 line:')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Show all/ })).toBeNull()
    expect(approve()).toBeEnabled()
  })

  it('says a study replaces the script of that name', () => {
    renderPending([
      save({
        args: { filename: 'ema.oscript', replace: true, source: 'plot(close)\n', hidden: [] },
      }),
    ])
    expect(screen.getByText('Replace the OpenScript study ema.oscript')).toBeInTheDocument()
    expect(screen.getByText(/whose source is kept as a \.bak file/)).toBeInTheDocument()
  })

  it('shows a workflow as it is stored, inactive', () => {
    renderPending([
      save({
        tool_name: 'save_flow',
        args: { name: 'Funds (imported)', workflow: '{\n  "nodes": []\n}', hidden: [] },
      }),
    ])
    const card = screen
      .getByText('Save the workflow "Funds (imported)" to Flow')
      .closest('li') as HTMLElement
    expect(within(card).getByText('The whole workflow, 3 lines:')).toBeInTheDocument()
    expect(
      within(card).getByText('It is saved inactive and does not run until you activate it.')
    ).toBeInTheDocument()
    expect(approve()).toBeEnabled()
  })

  it('keeps Approve off for every call when one save cannot be shown', () => {
    renderPending([
      save({ id: 'req-1', tool_name: 'cancel_all_orders', args: {} }),
      save({
        id: 'req-2',
        args: { filename: 'x', source: '', hidden: [HIDDEN] },
        missing: ['source'],
      }),
    ])
    expect(approve()).toBeDisabled()
  })
})
