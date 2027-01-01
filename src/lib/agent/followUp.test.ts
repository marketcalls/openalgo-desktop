import { describe, expect, it } from 'vitest'
import { followUpChoices, parseFollowUpDefault, resolveFollowUp, waitsOnTrader } from './followUp'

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
  const asked = { role: 'user', pending: null, questions: [] }
  const answer = { role: 'assistant', pending: null, questions: [] }
  const paused = { role: 'assistant', pending: { runId: 'r' }, questions: [] }
  const questioning = { role: 'assistant', pending: null, questions: [{ id: 'q_1' }] }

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

  it('ignores a card on an older answer', () => {
    expect(waitsOnTrader([asked, paused, asked, answer])).toBe(false)
  })
})
