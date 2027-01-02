import { describe, expect, it } from 'vitest'
import {
  followUpChoices,
  newestTurn,
  parseFollowUpDefault,
  resolveFollowUp,
  retryableReply,
  serverStartedTurn,
  waitsOnTrader,
} from './followUp'

describe('resolveFollowUp', () => {
  it('is an ordinary send while nothing runs', () => {
    expect(
      resolveFollowUp({ running: false, alternate: false, preferred: 'steer', canSteer: true })
    ).toBeNull()
  })

  it('does the default on Enter and the other with the alternate key', () => {
    const steer = { running: true, preferred: 'steer' as const, canSteer: true }
    expect(resolveFollowUp({ ...steer, alternate: false })).toBe('steer')
    expect(resolveFollowUp({ ...steer, alternate: true })).toBe('queue')
    const queue = { running: true, preferred: 'queue' as const, canSteer: true }
    expect(resolveFollowUp({ ...queue, alternate: false })).toBe('queue')
    expect(resolveFollowUp({ ...queue, alternate: true })).toBe('steer')
  })

  it('queues either way when the turn cannot take a message', () => {
    const blocked = { running: true, preferred: 'steer' as const, canSteer: false }
    expect(resolveFollowUp({ ...blocked, alternate: false })).toBe('queue')
    expect(resolveFollowUp({ ...blocked, alternate: true })).toBe('queue')
  })
})

describe('followUpChoices', () => {
  it('lists the default first, then the other, then Stop and send', () => {
    expect(followUpChoices('steer', true)).toEqual(['steer', 'queue', 'restart'])
    expect(followUpChoices('queue', true)).toEqual(['queue', 'steer', 'restart'])
    expect(followUpChoices('steer', false)).toEqual(['queue', 'restart'])
  })
})

describe('parseFollowUpDefault', () => {
  it('reads queue, and steer for anything else', () => {
    expect(parseFollowUpDefault('queue')).toBe('queue')
    expect(parseFollowUpDefault('steer')).toBe('steer')
    expect(parseFollowUpDefault(undefined)).toBe('steer')
    expect(parseFollowUpDefault('restart')).toBe('steer')
  })
})

describe('waitsOnTrader', () => {
  const turn = { compaction: null, pending: null, questions: [] }
  const asked = { ...turn, role: 'user' }
  const answer = { ...turn, role: 'assistant' }
  const paused = { ...answer, pending: { runId: 'r' } }
  const questioning = { ...answer, questions: [{ id: 'q_1' }] }
  const summary = { ...turn, role: 'compaction', compaction: { by: 'manual' } }
  const fresh = { ...turn, role: 'compaction', compaction: { by: 'fresh' } }

  it('is true while the newest answer holds an approval', () => {
    expect(waitsOnTrader([asked, answer])).toBe(false)
    expect(waitsOnTrader([asked, paused])).toBe(true)
    expect(waitsOnTrader([asked, paused, asked])).toBe(true)
    expect(waitsOnTrader([])).toBe(false)
  })

  it('is true at a question until the trader says something', () => {
    expect(waitsOnTrader([asked, questioning])).toBe(true)
    expect(waitsOnTrader([asked, questioning, asked])).toBe(false)
    expect(waitsOnTrader([asked, questioning, asked, answer])).toBe(false)
  })

  it('looks past a summary, and not past a fresh start', () => {
    expect(waitsOnTrader([asked, questioning, summary])).toBe(true)
    expect(waitsOnTrader([asked, questioning, fresh])).toBe(false)
    expect(newestTurn([asked, answer, summary])).toBe(answer)
    expect(newestTurn([asked, answer, fresh, summary])).toBe(fresh)
    expect(newestTurn([summary])).toBeNull()
  })

  it('ignores a card on an older answer', () => {
    expect(waitsOnTrader([asked, paused, asked, answer])).toBe(false)
  })
})

describe('serverStartedTurn', () => {
  const asked = (origin: string | null, sentMidTurn = false) => ({
    role: 'user',
    origin,
    sentMidTurn,
  })
  const answer = { role: 'assistant', origin: null, sentMidTurn: false }

  it('is true while the newest question is one the trader did not type', () => {
    expect(serverStartedTurn([asked(null), answer, asked('watch'), answer])).toBe(true)
    expect(serverStartedTurn([asked('check_back')])).toBe(true)
  })

  it('is false once the trader asks again, and for a message sent into a turn', () => {
    expect(serverStartedTurn([asked('watch'), answer, asked(null), answer])).toBe(false)
    expect(serverStartedTurn([asked(null), asked('watch', true)])).toBe(false)
    expect(serverStartedTurn([])).toBe(false)
  })
})

describe('retryableReply', () => {
  const turn = (id: string, role: string, more = {}) => ({
    id,
    role,
    origin: null,
    sentMidTurn: false,
    compaction: null,
    report: null,
    ...more,
  })
  const asked = turn('q', 'user')
  const reply = turn('a', 'assistant')
  const report = turn('r', 'assistant', { report: { routine: 'Gap scan' } })

  it('is the newest answer, to a question the trader typed', () => {
    expect(retryableReply([asked, reply])).toBe('a')
    expect(retryableReply([report, asked, reply])).toBe('a')
    expect(retryableReply([asked, turn('m', 'user', { sentMidTurn: true }), reply])).toBe('a')
    expect(
      retryableReply([asked, reply, turn('s', 'compaction', { compaction: { by: 'auto' } })])
    ).toBe('a')
  })

  it('is none once a report follows, or while nobody typed the question', () => {
    expect(retryableReply([asked, reply, report])).toBeNull()
    expect(retryableReply([turn('w', 'user', { origin: 'watch' }), reply])).toBeNull()
    expect(retryableReply([asked])).toBeNull()
    expect(retryableReply([])).toBeNull()
  })
})
