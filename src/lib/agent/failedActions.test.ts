import { describe, expect, it } from 'vitest'
import type { ToolCall } from '@/api/agent'
import { failedActions, failureOf } from './failedActions'

describe('failed actions', () => {
  it('says an order the server marked failed, in the reason it gave, whoever names the tool', () => {
    expect(
      failedActions([
        {
          id: 'a',
          name: 'place_order',
          writes: true,
          ok: true,
          failed: true,
          reason: 'Margin is short by 1,200.',
        },
        {
          id: 'b',
          name: 'mcp__openalgo__cancel_order',
          writes: true,
          ok: true,
          failed: true,
          reason: 'Margin is short by 1,200.',
        },
        { id: 'c', name: 'close_position', writes: true, ok: false, failed: true },
      ])
    ).toEqual([
      { id: 'a', text: 'Place order did not go through. Margin is short by 1,200.' },
      { id: 'b', text: 'Cancel order did not go through. Margin is short by 1,200.' },
      { id: 'c', text: 'Close position did not go through. It returned an error.' },
    ])
  })

  it('reads nothing from the result: a refusal the server did not mark stays hidden', () => {
    const wrapped = [
      '<tool_result tool="place_order">',
      JSON.stringify({ ok: false, status: 'error', message: 'Margin is short.' }),
      '</tool_result>',
    ].join('\n')

    expect(
      failedActions([{ id: 'a', name: 'place_order', writes: true, ok: true, result: wrapped }])
    ).toEqual([])
  })

  it.each(['request_mcp_action', 'save_openscript', 'save_flow'])(
    'says a %s call that changed nothing because it failed',
    (name) => {
      const failed = failedActions([{ id: 'a', name, writes: true, ok: true, failed: true }])

      expect(failed).toHaveLength(1)
      expect(failed[0].text).toMatch(/did not go through\. It returned an error\.$/)
    }
  )

  it('leaves out calls that went through and reads that failed', () => {
    expect(
      failedActions([
        { id: 'a', name: 'place_order', writes: true, ok: true, failed: false },
        { id: 'b', name: 'get_funds', ok: false, failed: true, reason: 'x' },
        { id: 'c', name: 'place_order', writes: true, ok: false, loaded: true },
      ])
    ).toEqual([])
  })
})

describe('an action nothing is known of', () => {
  const lost: ToolCall = { id: 'a', name: 'place_order', writes: true, ok: true, unclear: true }
  const text =
    'Place order may or may not have gone through. Check your order book and positions before you ask for it again.'

  it('is never said to have failed, or the trader places it twice', () => {
    expect(failedActions([lost])).toEqual([{ id: 'a', text }])
    expect(failedActions([{ ...lost, failed: true, reason: 'Timed out.' }])[0].text).toBe(text)
  })

  it('is one that had not ended when the answer stopped, and not one that still runs', () => {
    const begun: ToolCall = { id: 'a', name: 'place_order', writes: true }
    expect(failedActions([begun])).toEqual([{ id: 'a', text }])
    expect(failedActions([begun], true)).toEqual([])
    expect(failedActions([{ id: 'b', name: 'get_funds' }])).toEqual([])
  })

  it('sends the trader to what a save may have written', () => {
    expect(failedActions([{ ...lost, name: 'save_flow' }])[0].text).toContain('your saved flows')
    expect(failedActions([{ ...lost, name: 'save_openscript' }])[0].text).toContain(
      'your saved scripts'
    )
  })

  it('sends the trader to the connected service for a request, not to the order book', () => {
    const args = { server: 'acme', tool: 'save_note' }
    expect(failedActions([{ ...lost, name: 'request_mcp_action', args }])[0].text).toBe(
      'Save note may or may not have gone through. Look in the connected service before you ask for it again.'
    )
  })

  it('sends the trader to the memory for what a bot may have kept, not to the order book', () => {
    expect(failedActions([{ ...lost, name: 'memory_update' }])[0].text).toBe(
      "Update its memory may or may not have gone through. Look in this bot's memory before you ask for it again."
    )
    expect(failedActions([{ ...lost, name: 'skill_manage' }])[0].text).toBe(
      "Update its skills may or may not have gone through. Look at the skills in this bot's memory before you ask for it again."
    )
  })
})

it.each([
  ['routine_manage', 'Update automations'],
  ['routine_code', "Write an automation's code"],
  ['routine_resume', 'Resume an automation'],
  ['routine_delete', 'Delete an automation'],
])('sends the trader to the Automations page for what %s may have done', (name, step) => {
  expect(failedActions([{ id: 'a', name, writes: true, unclear: true }])[0].text).toBe(
    `${step} may or may not have gone through. Look at the Automations page before you ask for it again.`
  )
})

describe('the failure a frame or a stored call carries', () => {
  it.each([
    [
      { failed: true, reason: 'Margin is short.' },
      { failed: true, reason: 'Margin is short.' },
    ],
    [{ failed: true, reason: null }, { failed: true }],
    [{ failed: true, reason: '' }, { failed: true }],
    [{ failed: false, reason: 'x' }, {}],
    [{}, {}],
    [{ unclear: true, failed: true, reason: 'x' }, { unclear: true }],
    [{ unclear: false }, {}],
  ])('keeps %j as %j', (source, kept) => {
    expect(failureOf(source)).toEqual(kept)
  })
})
