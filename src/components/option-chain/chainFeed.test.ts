import { describe, expect, it } from 'vitest'
import type { ExpiryLookup, ExpiryLookupPhase } from '@/hooks/useExpiryLookup'
import type { StreamStatus } from '@/hooks/useOptionChainLive'
import { chainFeedText, chainOnItsWay } from './chainFeed'

const feed = (streamStatus: StreamStatus, more = {}) =>
  chainFeedText({
    isPaused: false,
    isConnected: true,
    streamStatus,
    streamingSymbols: 12,
    requestedSymbols: 42,
    ...more,
  })

const lookup = (phase: ExpiryLookupPhase): ExpiryLookup => ({
  phase,
  exchange: 'NFO',
  underlying: 'NIFTY',
  expiries: [],
  message: '',
  retry: () => {},
})

describe('chainFeedText (TOOLS-10)', () => {
  it('says how much of the chain streams', () => {
    expect(feed('live')).toBe('Streaming 12 of 42 symbols')
  })

  it('says why a connected feed is only polled', () => {
    expect(feed('waiting')).toBe('Polling, waiting for live prices')
    expect(feed('stale')).toBe('Polling, live prices stalled')
    expect(feed('refused')).toBe('Polling, live prices refused')
    expect(feed('connecting')).toBe('Polling')
  })

  it('says paused and disconnected', () => {
    expect(feed('live', { isPaused: true })).toBe('Paused')
    expect(feed('off', { isConnected: false })).toBe('Disconnected')
  })
})

describe('chainOnItsWay (TOOLS-02)', () => {
  it('holds only while a chain can still arrive', () => {
    expect(chainOnItsWay('key', lookup('loading'))).toBe(true)
    expect(chainOnItsWay('key', lookup('ready'))).toBe(true)
    for (const phase of ['idle', 'empty', 'master', 'signin', 'failed'] as const) {
      expect(chainOnItsWay('key', lookup(phase))).toBe(false)
    }
    expect(chainOnItsWay(null, lookup('ready'))).toBe(false)
  })
})
