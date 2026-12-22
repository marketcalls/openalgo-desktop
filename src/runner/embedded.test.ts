/**
 * Desktop: the server build's embedded runner entry (`embedded.ts`). The
 * server runs it in QuickJS; here it runs on Node against a fake host, and
 * the source of both entries is pinned to the one session, driver and
 * transport, so the page and the server cannot drift.
 */

import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { canonicalise, check, DiagnosticBag, emit, parse, sourceFile } from 'openalgo-script'
import { describe, expect, it } from 'vitest'
import { type EmbeddedHost, type HostAnswer, hostFetcher, startRun } from './embedded'

const SOURCE = `version 1

strategy("Up close", overlay = true, qty = 1)

if close > open
    buy()
`

function compile(text: string): string {
  const file = sourceFile('up.oscript', text)
  const bag = new DiagnosticBag()
  const { program } = emit(file, check(file, parse(file, bag), bag), bag)
  if (program === undefined) throw new Error('did not compile')
  return canonicalise(program)
}

const MIN = 60_000
const T0 = Date.UTC(2026, 9, 5, 4, 0, 0)

interface Seen {
  method: string
  path: string
  token: string
  body: string | null
}

/** A host answering the run's channel as the app does, and recording it. */
function fakeHost(answers: Record<string, unknown[]>) {
  const seen: Seen[] = []
  let live = 0
  let replayed = 0
  let executed = 0
  const host: EmbeddedHost = {
    async request(method, path, token, body): Promise<HostAnswer> {
      seen.push({ method, path, token, body })
      const tail = path.split('/').pop()?.split('?')[0] ?? ''
      const next = answers[tail]?.shift() ?? { status: 'success', messages: [], stop: true }
      return { status: 200, body: JSON.stringify(next) }
    },
    live() {
      live += 1
    },
    bar() {
      if (live === 0) replayed += 1
      else executed += 1
    },
  }
  return { host, seen, lives: () => live, bars: () => ({ replayed, executed }) }
}

describe('the embedded runner entry', () => {
  it('hands the transport a fetch over the host: method, path, token, body', async () => {
    const { host, seen } = fakeHost({ log: [{ status: 'success' }] })
    const fetcher = hostFetcher(host)
    const answer = await fetcher('/openscript/runner/host/r/log', {
      method: 'POST',
      headers: { 'X-Runner-Token': 'secret', 'Content-Type': 'application/json' },
      body: '{"lines":[]}',
    })
    expect(seen).toEqual([
      {
        method: 'POST',
        path: '/openscript/runner/host/r/log',
        token: 'secret',
        body: '{"lines":[]}',
      },
    ])
    expect(answer.status).toBe(200)
    expect(answer.ok).toBe(true)
    expect(await answer.json()).toEqual({ status: 'success' })
  })

  it('runs a session to its end and says when the replay is over', async () => {
    const bars = [0, 1, 2].map((i) => ({
      time: T0 + i * MIN,
      open: 100 + i,
      high: 102 + i,
      low: 98 + i,
      close: 101 + i,
      volume: 10,
    }))
    const {
      host,
      seen,
      lives,
      bars: timed,
    } = fakeHost({
      spec: [
        {
          status: 'success',
          run: {
            id: 'openscript_up',
            file: 'up.oscript',
            symbol: 'SBIN',
            exchange: 'NSE',
            interval: '1m',
            incarnation: 1,
          },
          program: compile(SOURCE),
          inputs: {},
          facts: { instrument: { timezone: 'Asia/Kolkata', tickSize: 0.05, hasVolume: true } },
        },
      ],
      bars: [{ status: 'success', data: bars }],
      // Two bars together, as after an outage.
      inbox: [
        {
          status: 'success',
          messages: [
            {
              seq: 1,
              incarnation: 1,
              kind: 'bars',
              bars: [3, 4].map((i) => ({ ...bars[0], time: T0 + i * MIN })),
            },
          ],
          stop: true,
        },
      ],
    })
    await startRun('openscript_up', 'secret', host)
    expect(lives()).toBe(1)
    // The host times each bar by itself.
    expect(timed()).toEqual({ replayed: 3, executed: 2 })
    const asked = seen.map((s) => `${s.method} ${s.path.replace(/\?.*$/, '')}`)
    expect(asked[0]).toBe('GET /openscript/runner/host/openscript_up/spec')
    expect(asked[1]).toBe('GET /openscript/runner/host/openscript_up/bars')
    expect(asked).toContain('GET /openscript/runner/host/openscript_up/inbox')
    expect(seen.every((s) => s.token === 'secret')).toBe(true)
    // Nothing was ended: the app said stop.
    expect(asked).not.toContain('POST /openscript/runner/host/openscript_up/ended')
  })

  it('shares the page entry’s session, driver and transport, never a copy', () => {
    const read = (name: string) => readFileSync(join(process.cwd(), 'src', 'runner', name), 'utf8')
    for (const entry of ['main.ts', 'embedded.ts']) {
      const text = read(entry)
      expect(text).toContain("import { runSession } from './session'")
      expect(text).toMatch(/import \{[^}]*httpTransport[^}]*\} from '\.\/transport'/)
      expect(text).not.toMatch(/class Driver|new Driver/)
    }
    expect(read('session.ts')).toContain("from './driver'")
  })
})
