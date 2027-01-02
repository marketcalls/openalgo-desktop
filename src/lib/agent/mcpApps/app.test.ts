/** `usedInChat` is what the chat's Used in this session lists. */

import { describe, expect, it } from 'vitest'
import type { ToolCall } from '@/api/agent'
import { connectorOf, usedAnything, usedInChat } from './app'

function call(overrides: Partial<ToolCall> = {}): ToolCall {
  return {
    id: 'c1',
    name: 'call_mcp_tool',
    args: { server: 'excalidraw', tool: 'read_me' },
    ok: true,
    ...overrides,
  }
}

describe('usedInChat', () => {
  it('lists connectors, skills and the web, each once, from finished steps only', () => {
    const used = usedInChat([
      [
        call(),
        call({ id: 'c2', args: { server: 'excalidraw', tool: 'create_view' } }),
        call({ id: 'c3', name: 'list_mcp_tools', args: { server: 'nse_bhavcopy' } }),
        call({ id: 'c4', args: { server: 'broken' }, ok: false }),
      ],
      [
        call({ id: 'c5', name: 'get_skill_instructions', args: { skill_name: 'openscript' } }),
        call({ id: 'c6', name: 'WebSearch', args: { query: 'nifty' } }),
        call({ id: 'c7', name: 'get_quotes', args: { symbol: 'SBIN' } }),
      ],
    ])
    expect(used).toEqual({
      connectors: ['excalidraw', 'nse_bhavcopy'],
      skills: ['openscript'],
      web: true,
    })
    expect(usedAnything(used)).toBe(true)
  })

  it('lists nothing for a chat that used nothing', () => {
    const used = usedInChat([[call({ name: 'get_quotes', args: {} })], []])
    expect(usedAnything(used)).toBe(false)
  })

  it("reads a connector step's server from its own tools only", () => {
    expect(connectorOf(call())).toBe('excalidraw')
    expect(connectorOf(call({ name: 'get_quotes' }))).toBeNull()
  })
})
