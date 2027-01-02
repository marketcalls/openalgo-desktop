/**
 * A connector's own view in the chat: live and after a reload, with the
 * steps shown or not, and only ever for the chat it was made in.
 */

import { act, render, renderHook, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentMcpApp, ChatMessage } from '@/api/agent'
import { hydrateMessages } from '@/lib/agent/hydrate'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
import { useAgentStream } from '@/lib/agent/useAgentStream'
import { useViewHost } from '@/lib/agent/viewHost'
import { Message } from './Message'

let replies: AgentFrame[] = []

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async ({ onFrame }: AgentStreamRequest) => {
    for (const frame of replies) onFrame(frame)
  },
}))

vi.mock('./mcpApps/McpAppCard', () => ({
  McpAppCard: ({ app }: { app: AgentMcpApp }) => (
    <div data-testid="view">{`${app.server_title} in chat ${useViewHost().conversationId}`}</div>
  ),
}))

const APP: AgentMcpApp = {
  server: 'excalidraw',
  server_title: 'Excalidraw',
  tool: 'create_view',
  tool_title: 'Create view',
  page: 'a'.repeat(64),
  call: 'b'.repeat(64),
}

const start = (id: string): AgentFrame => ({
  type: 'tool_start',
  id,
  name: 'call_mcp_tool',
  args: { server: 'excalidraw', tool: 'create_view' },
})
const end = (id: string): AgentFrame => ({
  type: 'tool_end',
  id,
  name: 'call_mcp_tool',
  ok: true,
  result: '{}',
  duration: 1,
})
const view = (id: string, more: Partial<AgentMcpApp> = {}): AgentFrame => ({
  type: 'mcp_app',
  tool_id: id,
  ...APP,
  ...more,
})

async function answered(frames: AgentFrame[]) {
  replies = frames
  const { result } = renderHook(() => useAgentStream())
  await act(async () => {
    await result.current.send('Draw a flow chart')
  })
  return result.current.messages[result.current.messages.length - 1]
}

function stored(app: unknown, ok = true) {
  const row: ChatMessage = {
    id: 1,
    conversation_id: 7,
    role: 'assistant',
    content: 'Here it is.',
    tools: [
      { id: 'c1', name: 'call_mcp_tool', args: {}, ok, result: '{}', app: app as AgentMcpApp },
    ],
    notices: [],
    created_at: '2027-01-02T00:00:00+00:00',
  }
  return hydrateMessages([row])[0]
}

beforeEach(() => {
  replies = []
})

describe("a connector's own view in the chat", () => {
  it('is put on the call it belongs to, and the first one stays', async () => {
    const turn = await answered([
      start('c1'),
      end('c1'),
      view('c1'),
      view('c1', { page: 'c'.repeat(64) }),
      view('unknown'),
      { type: 'done', reason: 'stop' },
    ])
    expect(turn.tools.map((tool) => tool.app)).toEqual([APP])
  })

  it('is left out when the frame is not one OpenAlgo sends', async () => {
    const turn = await answered([
      start('c1'),
      end('c1'),
      view('c1', { page: '../../auth/logout' }),
      { type: 'done', reason: 'stop' },
    ])
    expect(turn.tools[0].app).toBeUndefined()
  })

  it('shows after a reload, in the chat it was made in', () => {
    render(<Message message={stored(APP)} conversationId={7} />)
    expect(screen.getByTestId('view')).toHaveTextContent('Excalidraw in chat 7')
  })

  it('shows with the steps hidden too', () => {
    render(<Message message={stored(APP)} conversationId={7} showToolCalls={false} />)
    expect(screen.getByTestId('view')).toBeInTheDocument()
  })

  it('does not show for a call that failed, or for a stored value that is no view', () => {
    const { rerender } = render(<Message message={stored(APP, false)} conversationId={7} />)
    expect(screen.queryByTestId('view')).toBeNull()
    rerender(<Message message={stored({ ...APP, call: 'x' })} conversationId={7} />)
    expect(screen.queryByTestId('view')).toBeNull()
  })
})
