/**
 * Following an answer the server writes to its end whether or not a page is
 * open (web #2604): what a page draws when it comes back, what Stop does
 * before the run has a name, and what a turn left behind may still touch.
 */

import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { _resetLiveStatusForTests, turnStatus } from './liveStatus'
import type { AgentFrame, AgentStreamRequest } from './stream'
import { createAgentMessage, useAgentStream } from './useAgentStream'

/** A frame to deliver, or a wait the stream holds open on before the next one. */
type Step = AgentFrame | ((signal?: AbortSignal) => Promise<void>)

let replies: Step[] = []
/** The server kept the question among the waiting messages of its chat (202). */
let kept = false

/** What each stream was asked for, in order. */
const requests: Array<{ path: string; body: unknown }> = []

const cancelRun = vi.hoisted(() => vi.fn(async (_runId: string) => ({})))
vi.mock('@/api/agent', () => ({ cancelRun }))

vi.mock('./stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./stream')>()),
  streamAgentFrames: async ({ path, body, signal, onFrame }: AgentStreamRequest) => {
    requests.push({ path, body })
    for (const step of replies) {
      if (typeof step === 'function') await step(signal)
      // The reader itself does not know that nobody listens any more.
      else onFrame(step)
    }
    return kept
  },
}))

function untilAborted(signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal?.aborted) resolve()
    signal?.addEventListener('abort', () => resolve(), { once: true })
  })
}

function nextTask(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0))
}

/** A wait the test ends itself. */
function gate() {
  let open = () => {}
  const opened = new Promise<void>((resolve) => {
    open = resolve
  })
  return { step: () => opened, open: () => open() }
}

beforeEach(() => {
  replies = []
  kept = false
  requests.length = 0
  cancelRun.mockClear()
  window.sessionStorage.clear()
})

const question = () => createAgentMessage('user', 'How is NIFTY?', { id: 'stored-31' })
const liveStart: AgentFrame = {
  type: 'start',
  run_id: 'run-9',
  session_id: 'session-9',
  conversation_id: 7,
  user_message_id: 31,
}

describe('useAgentStream rejoin', () => {
  it('replays the running answer after the stored question', async () => {
    replies = [liveStart, { type: 'token', delta: 'Still ' }, { type: 'token', delta: 'working' }]
    const { result } = renderHook(() => useAgentStream())

    let followed = false
    await act(async () => {
      result.current.setConversation(7, [question()])
      followed = await result.current.rejoin()
    })

    expect(followed).toBe(true)
    expect(requests).toEqual([{ path: '/conversations/7/live', body: { after: 0 } }])
    expect(result.current.messages.map((item) => [item.id, item.content])).toEqual([
      ['stored-31', 'How is NIFTY?'],
      [expect.stringMatching(/^assistant-/), 'Still working'],
    ])
    expect(result.current.messages[1].runId).toBe('run-9')
    expect(result.current.running).toBe(false)
  })

  it('leaves an earlier question alone when a resumed run names the one it answers', async () => {
    replies = [liveStart, { type: 'token', delta: 'Order placed.' }]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      result.current.setConversation(7, [
        question(),
        createAgentMessage('assistant', 'Shall I?', { id: 'stored-32' }),
        createAgentMessage('user', 'Typed by voice', { id: 'user-local' }),
      ])
      await result.current.rejoin()
    })

    expect(result.current.messages.map((item) => item.id).slice(0, 3)).toEqual([
      'stored-31',
      'stored-32',
      'user-local',
    ])
  })

  it('adds nothing when no answer is left to follow', async () => {
    const { result } = renderHook(() => useAgentStream())

    let followed = true
    await act(async () => {
      result.current.setConversation(7, [question()])
      followed = await result.current.rejoin()
    })

    expect(followed).toBe(false)
    expect(result.current.messages.map((item) => item.id)).toEqual(['stored-31'])
  })

  it('follows nothing in a chat that has no id yet', async () => {
    const { result } = renderHook(() => useAgentStream())

    let followed = true
    await act(async () => {
      followed = await result.current.rejoin()
    })

    expect(followed).toBe(false)
    expect(requests).toEqual([])
  })

  it('keeps following a chat opened while another was answering', async () => {
    replies = [
      { type: 'start', run_id: 'run-5', session_id: 'session-5', conversation_id: 5 },
      { type: 'token', delta: 'Old answer' },
      untilAborted,
      { type: 'token', delta: ' said to nobody' },
    ]
    const { result } = renderHook(() => useAgentStream())
    let first: Promise<unknown> = Promise.resolve()
    act(() => {
      first = result.current.send('first question')
    })
    await waitFor(() => expect(result.current.running).toBe(true))

    replies = [liveStart, nextTask, { type: 'token', delta: 'Live answer' }]
    let followed = false
    await act(async () => {
      result.current.setConversation(7, [question()])
      followed = await result.current.rejoin()
      await first
    })

    expect(followed).toBe(true)
    expect(result.current.messages.map((item) => item.content)).toEqual([
      'How is NIFTY?',
      'Live answer',
    ])
    expect(result.current.running).toBe(false)
    expect(cancelRun).not.toHaveBeenCalled()
  })

  it('can ask in a new chat at once after leaving one that was answering', async () => {
    const held = gate()
    replies = [liveStart, held.step]
    const { result } = renderHook(() => useAgentStream())
    let first: Promise<unknown> = Promise.resolve()
    act(() => {
      first = result.current.send('first question')
    })
    await waitFor(() => expect(result.current.running).toBe(true))

    act(() => result.current.reset())
    expect(result.current.running).toBe(false)
    replies = [{ type: 'token', delta: 'Second answer' }]
    await act(async () => {
      await result.current.send('second question')
      held.open()
      await first
    })

    expect(requests.map((request) => request.path)).toEqual(['/chat/stream', '/chat/stream'])
    expect(result.current.messages.map((item) => item.content)).toEqual([
      'second question',
      'Second answer',
    ])
  })
})

describe('useAgentStream stop', () => {
  it('cancels a run stopped before it had a name, as soon as it has one', async () => {
    const held = gate()
    replies = [held.step, liveStart, untilAborted]
    const { result } = renderHook(() => useAgentStream())
    let turn: Promise<unknown> = Promise.resolve()
    act(() => {
      turn = result.current.send('sell everything')
    })
    await waitFor(() => expect(result.current.running).toBe(true))

    await act(async () => {
      await result.current.stop()
    })
    expect(cancelRun).not.toHaveBeenCalled()
    await act(async () => {
      held.open()
      await turn
    })

    expect(cancelRun).toHaveBeenCalledExactlyOnceWith('run-9')
    expect(result.current.running).toBe(false)
  })

  it('stops waiting for a name on a second press', async () => {
    replies = [untilAborted]
    const { result } = renderHook(() => useAgentStream())
    let turn: Promise<unknown> = Promise.resolve()
    act(() => {
      turn = result.current.send('hello')
    })
    await waitFor(() => expect(result.current.running).toBe(true))

    await act(async () => {
      await result.current.stop()
      await result.current.stop()
      await turn
    })

    expect(result.current.running).toBe(false)
    expect(cancelRun).not.toHaveBeenCalled()
  })
})

describe('useAgentStream approval', () => {
  const pending = { runId: 'run-9', sessionId: 'session-9', requirements: [], paper: false }
  const waiting = () => createAgentMessage('assistant', '', { id: 'stored-32', pending })

  it.each([
    ['busy', pending],
    ['input', null],
  ] as const)(
    'refused as %s, offers the order again only if nothing was decided',
    async (kind, left) => {
      replies = [{ type: 'error', message: 'Not now.', kind }]
      const { result } = renderHook(() => useAgentStream())

      await act(async () => {
        result.current.setConversation(7, [question(), waiting()])
      })
      await act(async () => {
        await result.current.confirm({ 'req-1': true })
      })

      expect(result.current.messages.find((item) => item.id === 'stored-32')?.pending).toEqual(left)
      expect(result.current.error).toBe('Not now.')
    }
  )
})

describe('useAgentStream chart commands', () => {
  const draw = (price: number): AgentFrame => ({
    type: 'chart_command',
    commands: [{ op: 'draw', price }],
  })

  it('draws a followed answer once, however often it is followed', async () => {
    const onChartCommand = vi.fn()
    replies = [liveStart, draw(1), draw(2)]
    const first = renderHook(() => useAgentStream({ onChartCommand }))
    await act(async () => {
      await first.result.current.send('draw the levels')
    })
    first.unmount()

    // The panel opens again while the same answer goes on.
    replies = [liveStart, draw(1), draw(2), draw(3)]
    const second = renderHook(() => useAgentStream({ onChartCommand }))
    await act(async () => {
      second.result.current.setConversation(7, [question()])
      await second.result.current.rejoin()
    })

    expect(onChartCommand.mock.calls.map(([commands]) => commands[0].price)).toEqual([1, 2, 3])
  })

  it('draws all of a run resumed by an approval, which keeps its name', async () => {
    const onChartCommand = vi.fn()
    replies = [
      liveStart,
      draw(1),
      { type: 'confirm', run_id: 'run-9', session_id: 's', requirements: [] },
    ]
    const { result } = renderHook(() => useAgentStream({ onChartCommand }))
    await act(async () => {
      await result.current.send('draw, then buy')
    })

    replies = [liveStart, draw(4)]
    await act(async () => {
      await result.current.confirm({ 'req-1': true })
    })

    expect(onChartCommand.mock.calls.map(([commands]) => commands[0].price)).toEqual([1, 4])
  })
})

describe('useAgentStream questions', () => {
  it('puts the questions that ended the turn on its answer', async () => {
    replies = [
      { type: 'start', run_id: 'run-1', session_id: 'session-1', conversation_id: 7 },
      {
        type: 'question',
        id: 'q_1',
        questions: [{ question: 'Which expiry?', options: [{ label: 'Weekly' }] }],
      },
      { type: 'question', id: 'q_2', questions: [] },
      { type: 'done', reason: 'stop' },
    ]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      await result.current.send('Sell my straddle')
    })

    expect(result.current.messages[1].questions).toEqual([
      { id: 'q_1', questions: [{ question: 'Which expiry?', options: [{ label: 'Weekly' }] }] },
    ])
  })
})

describe('useAgentStream quick model', () => {
  it('names the quick model on the answer it gives, told before the run has a name', async () => {
    replies = [
      { type: 'quick_model', model: 'Claude Haiku 5.5' },
      liveStart,
      { type: 'token', delta: 'A covered call is' },
    ]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      await result.current.send('What is a covered call?')
    })
    replies = [liveStart, { type: 'token', delta: 'Done.' }]
    await act(async () => {
      await result.current.send('Buy 1 SBIN')
    })

    const answers = result.current.messages.filter((item) => item.role === 'assistant')
    expect(answers.map((item) => item.quickModel)).toEqual(['Claude Haiku 5.5', null])
  })
})

describe('useAgentStream steps', () => {
  const begun: AgentFrame = {
    type: 'start',
    run_id: 'run-1',
    session_id: 'session-1',
    conversation_id: 7,
  }

  it('keeps where each step stands in the answer and what became of it', async () => {
    replies = [
      begun,
      { type: 'token', delta: 'Placing it.' },
      { type: 'tool_start', id: 'c1', name: 'place_order', args: {}, writes: true },
      {
        type: 'tool_end',
        id: 'c1',
        name: 'place_order',
        ok: true,
        result: 'x',
        duration: 1,
        failed: true,
        reason: 'Margin is short.',
      },
      { type: 'token', delta: 'It was' },
      { type: 'token', delta: ' refused.' },
      { type: 'tool_start', id: 'c2', name: 'get_depth', args: {} },
      {
        type: 'tool_end',
        id: 'c2',
        name: 'get_depth',
        ok: false,
        result: '{}',
        duration: 0,
        loaded: true,
      },
      { type: 'done', reason: 'stop' },
    ]
    const { result } = renderHook(() => useAgentStream())
    await act(async () => {
      await result.current.send('Buy 1 SBIN')
    })

    const answer = result.current.messages[1]
    expect(answer.content).toBe('Placing it.\n\nIt was refused.')
    expect(answer.tools[0]).toMatchObject({
      at: 'Placing it.'.length,
      writes: true,
      failed: true,
      reason: 'Margin is short.',
    })
    expect(answer.tools[1]).toMatchObject({ ok: false, loaded: true })
  })

  it('says what an answer does while it runs, and nothing of it once it ended or a message went in', async () => {
    _resetLiveStatusForTests()
    const [working, steered, over] = [gate(), gate(), gate()]
    replies = [
      begun,
      { type: 'token', delta: 'Let me look.' },
      { type: 'status', phrase: 'Checking the NIFTY price', step: 'prices' },
      working.step,
      { type: 'steered', content: 'And SBIN?', message_id: 41, answer_id: 40 },
      steered.step,
      { type: 'status', phrase: '', step: 'writing' },
      over.step,
      { type: 'done', reason: 'stop' },
    ]
    const { result } = renderHook(() => useAgentStream())
    let sent: Promise<unknown> = Promise.resolve()
    act(() => {
      sent = result.current.send('How is NIFTY?')
    })
    const answering = () => result.current.messages[result.current.messages.length - 1]
    await waitFor(() =>
      expect(turnStatus(answering().id)).toEqual({
        phrase: 'Checking the NIFTY price',
        step: 'prices',
      })
    )
    const { id } = answering()

    await act(async () => working.open())
    await waitFor(() => expect(result.current.messages).toHaveLength(4))
    expect(answering().id).toBe(id)
    expect(turnStatus(id)).toBeNull()

    await act(async () => steered.open())
    await waitFor(() => expect(turnStatus(id)).toEqual({ phrase: '', step: 'writing' }))
    await act(async () => {
      over.open()
      await sent
    })
    expect(turnStatus(id)).toBeNull()
  })

  it('forgets what an answer left for another chat was doing', async () => {
    _resetLiveStatusForTests()
    replies = [begun, { type: 'status', phrase: 'Reading up', step: 'reading' }, untilAborted]
    const { result } = renderHook(() => useAgentStream())
    let sent: Promise<unknown> = Promise.resolve()
    act(() => {
      sent = result.current.send('How is NIFTY?')
    })
    const { id } = result.current.messages[1]
    await waitFor(() => expect(turnStatus(id)).not.toBeNull())

    await act(async () => {
      result.current.setConversation(9)
      await sent
    })
    expect(turnStatus(id)).toBeNull()
  })
})

describe('useAgentStream steer', () => {
  const steered = (answerId: number | string): AgentFrame => ({
    type: 'steered',
    content: 'And BANKNIFTY?',
    message_id: 41,
    answer_id: answerId,
  })

  it('closes the answer so far, then shows the message, then streams the rest', async () => {
    replies = [
      { type: 'start', run_id: 'run-1', session_id: 'session-1', conversation_id: 7 },
      { type: 'token', delta: 'Looking at NIFTY.' },
      steered(40),
      { type: 'token', delta: 'BANKNIFTY is up.' },
      { type: 'done', reason: 'stop' },
    ]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      await result.current.send('How is NIFTY?')
    })

    expect(result.current.messages.map((item) => [item.id, item.role, item.content])).toEqual([
      [expect.stringMatching(/^user-/), 'user', 'How is NIFTY?'],
      ['stored-40', 'assistant', 'Looking at NIFTY.'],
      ['stored-41', 'user', 'And BANKNIFTY?'],
      [expect.stringMatching(/^assistant-/), 'assistant', 'BANKNIFTY is up.'],
    ])
    expect(result.current.messages[1].streaming).toBe(false)
    expect(result.current.messages.map((item) => item.sentMidTurn)).toEqual([
      false,
      false,
      true,
      false,
    ])
  })

  it('shows only the message when the answer had nothing yet', async () => {
    replies = [
      { type: 'start', run_id: 'run-1', session_id: 'session-1', conversation_id: 7 },
      steered(''),
      { type: 'token', delta: 'BANKNIFTY is up.' },
      { type: 'done', reason: 'stop' },
    ]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      await result.current.send('How is NIFTY?')
    })

    expect(result.current.messages.map((item) => [item.role, item.content])).toEqual([
      ['user', 'How is NIFTY?'],
      ['user', 'And BANKNIFTY?'],
      ['assistant', 'BANKNIFTY is up.'],
    ])
  })

  it('adds nothing twice for a page that rejoined after the split was stored', async () => {
    replies = [
      {
        type: 'start',
        run_id: 'run-9',
        session_id: 'session-9',
        conversation_id: 7,
        user_message_id: 31,
      },
      { type: 'token', delta: 'Looking at NIFTY.' },
      steered(40),
      { type: 'token', delta: 'BANKNIFTY is up.' },
    ]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      result.current.setConversation(7, [
        createAgentMessage('user', 'How is NIFTY?', { id: 'stored-31' }),
        createAgentMessage('assistant', 'Looking at NIFTY.', { id: 'stored-40' }),
        createAgentMessage('user', 'And BANKNIFTY?', { id: 'stored-41' }),
      ])
      await result.current.rejoin()
    })

    expect(result.current.messages.map((item) => [item.id, item.content])).toEqual([
      ['stored-31', 'How is NIFTY?'],
      ['stored-40', 'Looking at NIFTY.'],
      ['stored-41', 'And BANKNIFTY?'],
      [expect.stringMatching(/^assistant-/), 'BANKNIFTY is up.'],
    ])
  })
})

describe('useAgentStream in a chat that answers unknown to the page', () => {
  it('takes a question the server kept waiting off the thread again, and says so', async () => {
    kept = true
    const { result } = renderHook(() => useAgentStream())
    act(() => result.current.setConversation(7, [question()]))

    let waits = false
    await act(async () => {
      waits = await result.current.send('And BANKNIFTY?')
    })

    expect(waits).toBe(true)
    expect(result.current.messages.map((item) => item.id)).toEqual(['stored-31'])
    expect(result.current.running).toBe(false)
    expect(result.current.error).toBeNull()
  })

  it('keeps a question the server began to answer', async () => {
    replies = [liveStart, { type: 'token', delta: 'Up.' }]
    const { result } = renderHook(() => useAgentStream())

    let waits = true
    await act(async () => {
      waits = await result.current.send('How is NIFTY?')
    })

    expect(waits).toBe(false)
    expect(result.current.messages).toHaveLength(2)
  })
})

describe('useAgentStream setup', () => {
  it('asks for a setup chat with the first message of a new chat only', async () => {
    replies = [liveStart]
    const { result } = renderHook(() => useAgentStream())

    await act(async () => {
      await result.current.send('Options', { setup: true })
    })
    await act(async () => {
      await result.current.send('And futures', { setup: true })
    })

    const asked = requests.map(({ body }) => body as Record<string, unknown>)
    expect(asked.map((body) => [body.conversation_id, body.setup])).toEqual([
      [null, true],
      [7, undefined],
    ])
  })
})
