import { describe, expect, it } from 'vitest'
import type { AgentSettings } from '@/api/agent'
import type { SchedulePreview } from '@/api/agentRoutines'
import { EVERY_MARKET_MINUTE, WEEKDAYS_PREVIEW } from '@/test/automationFixtures'
import { orderLimitLines } from './orderLimits'
import { bulkLine, chatLimitLine, mostLine, withUnseen } from './tradesAlone'

const LIMITS = {
  max_orders_per_session: 20,
  max_order_quantity: 1500,
  max_order_value: '1250.50',
  max_price_deviation_pct: '5',
  max_funds_utilization_pct: '25',
  symbol_allowlist: ['SBIN', 'INFY'],
  symbol_blocklist: [],
  allow_bulk_destructive: false,
} as unknown as AgentSettings

describe('what an automation that trades on its own can do at most', () => {
  it('counts the calls of a day by its schedule and by its limit on AI runs, whichever is less', () => {
    expect(mostLine(EVERY_MARKET_MINUTE, 24)).toBe(
      'Up to 10 order calls in a run and up to 24 runs a day: up to 240 order calls in a day.'
    )
    expect(mostLine({ ...EVERY_MARKET_MINUTE, runs_per_day: 5 }, 24)).toContain('up to 5 runs')
    expect(mostLine(WEEKDAYS_PREVIEW, 24)).toContain('up to 1 run a day: up to 10 order calls')
    const once = { kind: 'once', at: '2026-12-08 09:20', days: '', trading_days: false }
    expect(mostLine({ ...WEEKDAYS_PREVIEW, schedule: once } as SchedulePreview, 24)).toBe(
      'It runs once and makes up to 10 order calls by itself.'
    )
  })

  it('says which order limits hold, and which are not set', () => {
    expect(orderLimitLines(LIMITS)).toEqual([
      'One order is worth at most ₹1,250.50, with a quantity of at most 1,500.',
      'One buy uses at most 25% of your available funds.',
      'A limit or trigger price is at most 5% from the last price.',
      'It may trade only these symbols: SBIN, INFY.',
    ])
    const open = {
      ...LIMITS,
      max_price_deviation_pct: '100',
      max_funds_utilization_pct: '100.0',
      symbol_allowlist: [],
      symbol_blocklist: ['IDEA'],
    }
    expect(orderLimitLines(open).slice(1)).toEqual([
      'No limit on your funds is set, so one buy may use all that is available.',
      'No limit on how far a price may be from the last price is set.',
      'No list of allowed symbols is set, so it may trade every symbol but IDEA.',
    ])
  })

  it('says that the limit for one chat does not add up over its runs', () => {
    expect(chatLimitLine(LIMITS)).toContain('20 orders in one chat starts again with each run')
    expect(chatLimitLine({ ...LIMITS, max_orders_per_session: 1 })).toContain('limit of 1 order in')
    expect(chatLimitLine({ ...LIMITS, max_orders_per_session: 0 })).toContain('no order goes out')
  })

  it('says what one call may sweep, and whether the setting lets it', () => {
    expect(bulkLine(LIMITS)).toContain('so it can do neither')
    expect(bulkLine({ ...LIMITS, allow_bulk_destructive: true })).toContain('allow both')
  })
})

describe('a text as it is stored', () => {
  it('shows what nobody would see, and leaves lines and the joiners of a script alone', () => {
    const said = 'Buy\u200b one\u202e\n\tक्\u200dष\u{e0041}'
    expect(withUnseen(said)).toBe('Buy[U+200B] one[U+202E]\n\tक्\u200dष[U+E0041]')
  })
})
