/**
 * Desktop: how a session ends when its script does. The server's engine
 * ends with its session (`src-tauri/src/trading/runner/embedded/run.rs`), so
 * whatever the session has not asked for by then is never sent: a run whose
 * script stopped went on being shown as running, with no exits, until the
 * heartbeat ended it with another reason. The session therefore tells the
 * app why before it settles.
 */

import { canonicalise, check, DiagnosticBag, emit, parse, sourceFile } from 'openalgo-script'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { INPUTS_UNREADABLE } from './driver'
import { type EmbeddedHost, type HostAnswer, startRun } from './embedded'
import { TOLD_WITHIN_MS } from './session'

const MIN = 60_000
const T0 = Date.UTC(2026, 9, 5, 4, 0, 0)

function compile(text: string): string {
  const file = sourceFile('bad.oscript', text)
  const bag = new DiagnosticBag()
  const { program } = emit(file, check(file, parse(file, bag), bag), bag)
  if (program === undefined) throw new Error('did not compile')
  return canonicalise(program)
}

/** A script whose order on bar `index` is refused by the engine (OS7004). */
const stopsOnBar = (index: number) => `version 1

strategy("Bad", overlay = true, qty = 1)

if bar.index >= ${index}
    buy(qty = 0)
`

function bar(i: number) {
  return { time: T0 + i * MIN, open: 100, high: 102, low: 98, close: 101, volume: 10 }
}

/**
 * Run `source` over three bars of history and one live bar on a host that
 * answers in a later turn, as the server's does, except the paths in
 * `silent`, which it never answers. Answers what had been asked, and the
 * endings told, by the time the session settled.
 */
async function askedBySettling(source: string, inputs: unknown, silent: string[] = []) {
  const asked: string[] = []
  const ended: string[] = []
  let inbox = [{ seq: 1, incarnation: 1, kind: 'bars', bars: [bar(3)] }]
  const answers: Record<string, () => unknown> = {
    spec: () => ({
      status: 'success',
      run: {
        id: 'r',
        file: 'bad.oscript',
        symbol: 'SBIN',
        exchange: 'NSE',
        interval: '1m',
        incarnation: 1,
      },
      program: compile(source),
      inputs,
      facts: { instrument: { timezone: 'Asia/Kolkata', tickSize: 0.05, hasVolume: true } },
    }),
    bars: () => ({ status: 'success', data: [0, 1, 2].map(bar) }),
    inbox: () => {
      const messages = inbox
      inbox = []
      return { status: 'success', messages, stop: false }
    },
  }
  const host: EmbeddedHost = {
    request(_method, path, _token, body): Promise<HostAnswer> {
      const tail = path.split('/').pop()?.split('?')[0] ?? ''
      asked.push(tail)
      if (tail === 'ended') ended.push((JSON.parse(body ?? '{}') as { message: string }).message)
      if (silent.includes(tail)) return new Promise(() => undefined)
      const answer = answers[tail]?.() ?? { status: 'success' }
      return new Promise((resolve) => {
        setTimeout(() => resolve({ status: 200, body: JSON.stringify(answer) }), 1)
      })
    },
    live() {},
    bar() {},
  }
  await startRun('r', 'secret', host)
  return { asked: [...asked], ended: [...ended] }
}

describe('a session whose script stopped', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  it('tells the app the script’s reason for an error on a live bar before it settles', async () => {
    const { ended } = await askedBySettling(stopsOnBar(3), {})
    expect(ended).toHaveLength(1)
    expect(ended[0]).toMatch(/^bad\.oscript stopped on bar 3: OS7004 /)
  })

  it('tells the app the script’s reason for an error during the replay before it settles', async () => {
    const { ended } = await askedBySettling(stopsOnBar(1), {})
    expect(ended).toHaveLength(1)
    expect(ended[0]).toMatch(/^bad\.oscript stopped on bar 1: OS7004 /)
  })

  it('tells the app why the run did not start before it settles', async () => {
    const { ended } = await askedBySettling(stopsOnBar(3), 'not inputs')
    expect(ended).toEqual([`bad.oscript was not started: ${INPUTS_UNREADABLE}`])
  })

  it('settles all the same when the app never answers', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    const over = vi.fn()
    const run = askedBySettling(stopsOnBar(1), {}, ['ended']).then(over)
    await vi.advanceTimersByTimeAsync(TOLD_WITHIN_MS / 2)
    expect(over).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(TOLD_WITHIN_MS)
    await run
    expect(over).toHaveBeenCalledOnce()
    expect(vi.getTimerCount()).toBe(0)
  })
})
