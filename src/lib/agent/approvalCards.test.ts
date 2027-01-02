import { describe, expect, it } from 'vitest'
import listed from '../../../src-tauri/tests/fixtures/agent/approval_cards.json'
import { type ApprovalCard, approvalCard } from './approvalCards'

const { about: _about, ...cards } = listed

describe('the card of a tool that waits for the trader', () => {
  // The server's tests hold the same list to the tools the Agent is given.
  it.each(
    Object.entries(cards).flatMap(([card, tools]) =>
      tools.map((tool) => [tool, card as ApprovalCard] as const)
    )
  )('%s has the card made for it: %s', (tool, card) => {
    expect(approvalCard(tool)).toBe(card)
  })

  it.each(['a_tool_of_tomorrow', 'place_order ', ''])('"%s" has none', (tool) => {
    expect(approvalCard(tool)).toBeNull()
  })
})
