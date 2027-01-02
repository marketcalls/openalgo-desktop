import { describe, expect, it } from 'vitest'
import type { RoutineSchedule } from '@/api/agentRoutines'
import { routine } from '@/test/automationFixtures'
import {
  changesOf,
  draftOf,
  newDraft,
  saveStep,
  scheduleOf,
  skipsShortMonths,
  toggledDay,
  valuesOf,
} from './automationDraft'
import { istToday } from './routines'

/** 23:00 IST on Monday 7 December 2026, still the 7th in India and the 7th in UTC. */
const LATE_EVENING = new Date('2026-12-07T17:30:00Z')
/** 00:30 IST on Tuesday the 8th, still the 7th in UTC. */
const AFTER_MIDNIGHT = new Date('2026-12-07T19:00:00Z')

function stored(schedule: Partial<RoutineSchedule>) {
  return routine(1, {
    schedule: {
      kind: 'cron',
      at: '',
      days: '',
      every_minutes: 0,
      until: '',
      trading_days: false,
      cron: '',
      repeat: 0,
      ...schedule,
    },
  })
}

describe('automation drafts', () => {
  it("reads today's date in India, not in UTC", () => {
    expect(istToday(LATE_EVENING)).toBe('2026-12-07')
    expect(istToday(AFTER_MIDNIGHT)).toBe('2026-12-08')
  })

  it('sends every preset as the schedule the server stores', () => {
    const draft = { ...newDraft(LATE_EVENING), time: '09:20', tradingDays: true }

    expect(scheduleOf({ ...draft, preset: 'daily' })).toEqual({
      kind: 'daily',
      at: '09:20',
      days: '1234567',
      trading_days: true,
    })
    expect(scheduleOf({ ...draft, preset: 'weekly', days: '135' })).toMatchObject({
      kind: 'daily',
      days: '135',
    })
    expect(
      scheduleOf({ ...draft, preset: 'interval', everyMinutes: 5, until: '15:30', repeat: 6 })
    ).toEqual({
      kind: 'interval',
      at: '09:20',
      until: '15:30',
      every_minutes: 5,
      days: '12345',
      trading_days: true,
      repeat: 6,
    })
    expect(scheduleOf({ ...draft, preset: 'monthly', monthDay: 'L' })).toMatchObject({
      kind: 'cron',
      cron: '20 9 L * *',
    })
    expect(scheduleOf({ ...draft, preset: 'yearly', month: 3, monthDay: '15' })).toMatchObject({
      kind: 'cron',
      cron: '20 9 15 3 *',
    })
    expect(scheduleOf({ ...draft, preset: 'once', date: '2026-12-09' })).toEqual({
      kind: 'once',
      at: '2026-12-09 09:20',
    })
    expect(scheduleOf({ ...draft, preset: 'custom', text: ' every 15m ', repeat: 3 })).toEqual({
      text: 'every 15m',
      trading_days: true,
      repeat: 3,
    })
  })

  it('reads each stored schedule back into the preset that wrote it', () => {
    expect(draftOf(stored({ cron: '20 9 L * *' }))).toMatchObject({
      preset: 'monthly',
      time: '09:20',
      monthDay: 'L',
    })
    expect(draftOf(stored({ cron: '30 15 15 MAR *' }))).toMatchObject({
      preset: 'yearly',
      time: '15:30',
      month: 3,
      monthDay: '15',
    })
    expect(draftOf(stored({ kind: 'daily', at: '09:20', days: '1234567' }))).toMatchObject({
      preset: 'daily',
    })
    expect(draftOf(stored({ kind: 'daily', at: '09:20', days: '135' }))).toMatchObject({
      preset: 'weekly',
      days: '135',
    })
    expect(draftOf(stored({ kind: 'once', at: '2026-12-09 15:20' }))).toMatchObject({
      preset: 'once',
      date: '2026-12-09',
      time: '15:20',
    })
  })

  it('opens a cron line no preset wrote as custom, keeping its repeat apart', () => {
    const draft = draftOf(stored({ cron: '*/15 9-15 * * MON-FRI', trading_days: true, repeat: 4 }))

    expect(draft).toMatchObject({ preset: 'custom', text: '*/15 9-15 * * MON-FRI', repeat: 4 })
    expect(valuesOf(draft).schedule).toEqual({
      text: '*/15 9-15 * * MON-FRI',
      trading_days: true,
      repeat: 4,
    })
  })

  it('sends only the name when only the name changed, so the schedule stays as stored', () => {
    const cron = stored({ cron: '*/15 9-15 * * MON-FRI', trading_days: true, repeat: 4 })

    expect(changesOf(cron, { ...draftOf(cron), name: 'Tape' })).toEqual({ name: 'Tape' })
    expect(changesOf(cron, { ...draftOf(cron), task: 'Read the tape' })).toEqual({
      task: 'Read the tape',
    })
    expect(changesOf(cron, draftOf(cron))).toEqual({})
  })

  it('turns a done one-time routine back on when it gets a new time', () => {
    const done = routine(1, {
      done: true,
      enabled: false,
      schedule: {
        kind: 'once',
        at: '2026-12-07 09:00',
        days: '',
        every_minutes: 0,
        until: '',
        trading_days: false,
      },
    })

    expect(changesOf(done, { ...draftOf(done), date: '2026-12-09' })).toEqual({
      schedule: { kind: 'once', at: '2026-12-09 09:00' },
      enabled: true,
    })
    expect(changesOf(done, { ...draftOf(done), name: 'Expiry' })).toEqual({ name: 'Expiry' })
  })

  it('sends a webhook routine no schedule, and an event routine its event in capitals', () => {
    const draft = { ...newDraft(), name: 'Alerts', task: 'Read it', symbol: ' sbin ' }

    expect(valuesOf({ ...draft, trigger: 'webhook' })).not.toHaveProperty('schedule')
    expect(valuesOf({ ...draft, trigger: 'event', eventOn: 'order_filled' })).toMatchObject({
      event: { on: 'order_filled', symbol: 'SBIN' },
    })
  })

  it('keeps the chosen weekdays in order', () => {
    expect(toggledDay('135', '2')).toBe('1235')
    expect(toggledDay('135', '3')).toBe('15')
  })

  it('says a monthly day some months lack skips them, but not the last day', () => {
    const monthly = { ...newDraft(), preset: 'monthly' as const }

    expect(skipsShortMonths({ ...monthly, monthDay: '31' })).toBe(true)
    expect(skipsShortMonths({ ...monthly, monthDay: '28' })).toBe(false)
    expect(skipsShortMonths({ ...monthly, monthDay: 'L' })).toBe(false)
  })

  it('sends what a run may do and where its results go, and keeps both when nothing changes', () => {
    const offering = routine(4, {
      options: {
        web_search: false,
        trading_enabled: true,
        report_to: 'results',
        send_to: ['telegram', 'slack'],
      },
    })
    const draft = draftOf(offering)

    expect(draft).toMatchObject({ webSearch: false, trading: true, reportTo: 'results' })
    expect(draft.sendTo).toEqual(['telegram', 'slack'])
    expect(changesOf(offering, draft)).toEqual({})
    expect(changesOf(offering, { ...draft, trading: false, sendTo: ['slack'] }).options).toEqual({
      web_search: false,
      trading_enabled: false,
      report_to: 'results',
      send_to: ['slack'],
    })
  })

  it('trades on its own only on a schedule, and says yes to it only when it turns it on', () => {
    const offering = routine(4, {
      options: { web_search: true, trading_enabled: true },
      updated_at: '2026-12-08T03:50:00.000123+00:00',
    })
    const draft = { ...draftOf(offering), tradesAlone: true }

    expect(changesOf(offering, draft)).toMatchObject({
      options: { may_trade: true },
      confirms_trading_alone: true,
      as_of: '2026-12-08T03:50:00.000123+00:00',
    })
    const on = routine(4, { options: { ...offering.options, may_trade: true } })
    expect(draftOf(on).tradesAlone).toBe(true)
    expect(changesOf(on, draftOf(on))).toEqual({})
    const changed = changesOf(on, { ...draftOf(on), webSearch: false })
    expect(changed.options).toMatchObject({ may_trade: true })
    expect(changed).not.toHaveProperty('confirms_trading_alone')
    for (const other of [
      { trigger: 'webhook' as const },
      { runKind: 'check' as const, url: 'https://example.com' },
      { trading: false },
    ]) {
      const values = valuesOf({ ...draft, ...other })
      expect(values.options).not.toHaveProperty('may_trade')
      expect(values).not.toHaveProperty('confirms_trading_alone')
    }
  })

  it('makes an automation that offers no orders until the trader says so', () => {
    expect(valuesOf(newDraft()).options).toEqual({
      web_search: true,
      trading_enabled: false,
      report_to: 'main',
      send_to: [],
    })
  })

  describe('a check', () => {
    it('runs on a schedule, with the page it watches', () => {
      const values = valuesOf({
        ...newDraft(),
        runKind: 'check',
        trigger: 'webhook',
        url: ' https://example.com/notices ',
      })

      expect(values).toMatchObject({
        kind: 'check',
        trigger: 'schedule',
        check: { type: 'url', url: 'https://example.com/notices' },
      })
      expect(values.schedule).toBeDefined()
    })

    it('reads a stored one back unchanged, and sends only its new address', () => {
      const watcher = routine(3, { kind: 'check', check: { type: 'url', url: 'https://a.in/x' } })

      expect(draftOf(watcher)).toMatchObject({ runKind: 'check', url: 'https://a.in/x' })
      expect(changesOf(watcher, draftOf(watcher))).toEqual({})
      expect(changesOf(watcher, { ...draftOf(watcher), url: 'https://a.in/y' })).toEqual({
        check: { type: 'url', url: 'https://a.in/y' },
      })
    })
  })
})

describe('an automation with code', () => {
  const chart = { symbol: 'INFY', exchange: 'NSE', interval: '5m' }
  const stored = routine(1, {
    kind: 'code',
    code: 'plot(close, "A")',
    chart,
    code_approved: true,
    options: { web_search: false, trading_enabled: false },
  })

  it('is saved as it stands when nothing of its script changed', () => {
    expect(saveStep(stored, draftOf(stored))).toEqual({ step: 'nothing' })
    expect(saveStep(stored, { ...draftOf(stored), timeLimit: 30 })).toEqual({
      step: 'save',
      values: { time_limit: 30 },
    })
  })

  it.each([
    ['another script', { code: 'plot(open, "A")' }, { code: 'plot(open, "A")' }],
    ['another chart', { chartInterval: '15m' }, { chart: { ...chart, interval: '15m' } }],
  ])('%s is read first', (_, changed, values) => {
    expect(saveStep(stored, { ...draftOf(stored), ...changed })).toEqual({ step: 'read', values })
  })

  it('a new one is always read first, and one without code never is', () => {
    const draft = { ...newDraft(), name: 'A', runKind: 'code' as const, code: 'x' }
    expect(saveStep(null, draft).step).toBe('read')
    expect(saveStep(null, { ...draft, runKind: 'ai' }).step).toBe('save')
    expect(saveStep(null, { ...draft, runKind: 'check' }).step).toBe('save')
    expect(saveStep(null, { ...draft, runKind: 'check', checkType: 'code' }).step).toBe('read')
  })

  it('never sends a switch of a bot for one made of code', () => {
    const draft = { ...newDraft(), runKind: 'code' as const, trading: true, tradesAlone: true }
    expect(valuesOf(draft).options).toMatchObject({ web_search: false, trading_enabled: false })
    expect(valuesOf(draft).options).not.toHaveProperty('may_trade')
    expect(valuesOf(draft)).not.toHaveProperty('confirms_trading_alone')
  })
})
