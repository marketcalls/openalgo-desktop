import AxeBuilder from '@axe-core/playwright'
import { expect, type Locator, type Page, test } from '@playwright/test'
import { routine, routineRun, WEEKDAYS_PREVIEW } from '../src/test/automationFixtures'
import { builtinBot } from '../src/test/botFixtures'
import { brokerEntry, brokerList, saved } from '../src/test/brokerList'
import { chargeSettings, costReport, estimateFor } from '../src/test/sandboxChargesFixture'
import { stubTerminal } from './support/terminalAnswers'
import { stubTools } from './support/toolAnswers'

/**
 * Axe scans that fail on what they find.
 *
 * A violation of impact "serious" or "critical" fails the test unless its rule
 * is in ALLOWED below with the reason it was accepted. Lower impacts are
 * logged, not failed. An entry in ALLOWED is a reviewed decision, not a way to
 * make a red run green: name the pages it covers and why it cannot be fixed
 * now, and remove it once it is.
 */

/** A broker logged in, two with saved keys, and one with none. */
const BROKERS = brokerList([
  { ...saved(brokerEntry('zerodha', 'Zerodha', 'redirect'), {}), active: true },
  saved(brokerEntry('fyers', 'Fyers', 'redirect'), {}),
  saved(brokerEntry('angel', 'Angel One', 'form'), {}),
  brokerEntry('groww', 'Groww', 'form'),
])

type Impact = 'minor' | 'moderate' | 'serious' | 'critical'

const FAILING_IMPACTS: ReadonlySet<Impact> = new Set(['serious', 'critical'])

/** Rule id -> why it is accepted for now. */
const ALLOWED: Readonly<Record<string, string>> = {}

interface Finding {
  id: string
  impact: string | null | undefined
  targets: string[]
}

/** The serious and critical violations not accepted in ALLOWED. */
function blocking(
  violations: Awaited<ReturnType<AxeBuilder['analyze']>>['violations']
): Finding[] {
  return violations
    .filter((v) => FAILING_IMPACTS.has(v.impact as Impact) && !(v.id in ALLOWED))
    .map((v) => ({
      id: v.id,
      impact: v.impact,
      targets: v.nodes.map((n) => n.target.join(' ')),
    }))
}

/** Waits out fades: half-way through one a dialog's text has the contrast of neither end. */
async function settled(page: Page) {
  await page.evaluate(() =>
    Promise.all(
      document
        .getAnimations()
        // A spinner never ends.
        .filter((one) => Number.isFinite(one.effect?.getComputedTiming().endTime))
        .map((one) => one.finished.catch(() => {}))
    )
  )
}

async function scan(page: Page, configure: (axe: AxeBuilder) => AxeBuilder) {
  await settled(page)
  const results = await configure(new AxeBuilder({ page })).analyze()
  const logged = results.violations.filter((v) => !FAILING_IMPACTS.has(v.impact as Impact))
  if (logged.length > 0) {
    console.log(
      'Accessibility findings below the failing impact:',
      logged.map((v) => `${v.id} (${v.impact}): ${v.nodes.length} element(s)`)
    )
  }
  return blocking(results.violations)
}

const wcag = (axe: AxeBuilder) => axe.withTags(['wcag2a', 'wcag2aa'])

test.describe('Accessibility', () => {
  test('home page accessibility scan', async ({ page }) => {
    await page.goto('/')
    await page.waitForLoadState('networkidle')

    expect(await scan(page, wcag)).toEqual([])
  })

  test('login page accessibility scan', async ({ page }) => {
    await page.goto('/login')
    await page.waitForLoadState('networkidle')

    expect(await scan(page, wcag)).toEqual([])
  })

  test('color contrast check', async ({ page }) => {
    await page.goto('/')
    await page.waitForLoadState('networkidle')

    expect(await scan(page, (axe) => axe.withRules(['color-contrast']))).toEqual([])
  })

  // The check itself must be able to fail: a nameless button is a critical
  // "button-name" violation, so the same scan that passes the real page has
  // to report it once one is added.
  test('the scan reports a violation it is shown', async ({ page }) => {
    await page.goto('/login')
    await page.waitForLoadState('networkidle')
    await page.evaluate(() => {
      const button = document.createElement('button')
      button.id = 'axe-self-test'
      document.body.appendChild(button)
    })

    const found = await scan(page, wcag)
    expect(found).toContainEqual(
      expect.objectContaining({ id: 'button-name', targets: ['#axe-self-test'] })
    )
  })
})

/**
 * The signed-in pages a trader works in, with the signed-in shell (the
 * session is stubbed; every other call fails, so lists show their empty or
 * error states). Each must have no serious or critical finding beyond the
 * ones in KNOWN for it, and every KNOWN one must still be there: fixing one
 * means removing it here, and a new one fails.
 */
const SIGNED_IN_PAGES = [
  '/dashboard',
  '/orderbook',
  '/tradebook',
  '/positions',
  '/holdings',
  '/strategy',
  '/sandbox',
  '/logs',
  '/profile',
  '/profile?tab=broker',
  '/profile?tab=alerts',
  '/profile?tab=theme',
  '/profile?tab=totp',
  '/tools',
  '/health',
  '/flow',
  '/flow/shortcuts',
  '/search',
  '/websocket/test',
  '/websocket/order',
  '/logs/traffic',
  '/action-center',
  '/master-contract',
  '/sector-rotation',
  '/admin/holidays',
  '/admin/timings',
  '/chartink/new',
] as const

/**
 * Findings on the signed-in pages still open, rule id per page. Empty: the
 * ones carried over from OpenAlgo web (recorded 2026-10-20) are fixed here,
 * and the same edits are listed for the web in docs/web-sync/a11y-2026-10-20.md.
 * A new finding fails; one accepted for a reason goes here with that reason.
 */
const KNOWN: Readonly<Partial<Record<(typeof SIGNED_IN_PAGES)[number], readonly string[]>>> = {}

type Look = 'light' | 'dark' | 'analyzer'
const LOOKS = ['light', 'dark', 'analyzer'] as const

/** The theme store's persisted choice, as a trader who works in that look has it. */
async function wear(page: Page, look: Look) {
  await page.addInitScript(
    (state) => localStorage.setItem('openalgo-theme', JSON.stringify({ state, version: 1 })),
    {
      mode: look === 'dark' ? 'dark' : 'light',
      color: 'magenta',
      appMode: look === 'analyzer' ? 'analyzer' : 'live',
      nav: 'rail',
    }
  )
}

async function signedIn(page: Page, theme: 'light' | 'dark' = 'light') {
  if (theme === 'dark') {
    // The theme store's persisted choice, as a trader who picked dark has it.
    await page.emulateMedia({ colorScheme: 'dark' })
    await page.addInitScript(() =>
      localStorage.setItem(
        'openalgo-theme',
        JSON.stringify({ state: { mode: 'dark', color: 'default', appMode: 'live' }, version: 0 })
      )
    )
  }
  await page.route('**/auth/session-status', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        status: 'success',
        logged_in: true,
        authenticated: true,
        broker: 'angel',
        username: 'e2e',
        active_sessions: 1,
      }),
    })
  )
}

/** Health answers with a check in each state, as the stub's failures cannot show. */
async function stubHealth(page: Page) {
  const json = (body: unknown) => ({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify(body),
  })
  const feed = {
    name: 'market_data',
    connected: true,
    connected_for_s: 600,
    last_update_age_s: 1,
    received_since_connect: 12000,
    skipped_since_connect: {
      strategy: 0,
      scalping: 0,
      sandbox: 0,
      feed_clients: 0,
      order_relay: 0,
    },
    skipped_total_since_connect: 0,
    skipped_since_start: { strategy: 3, scalping: 7, sandbox: 0, feed_clients: 2, order_relay: 0 },
    skipped_total_since_start: 12,
  }
  await page.route('**/health/api/current', (route) =>
    route.fulfill(
      json({
        timestamp: new Date().toISOString(),
        sample_age_s: 5,
        fd: { count: 120, limit: 10240, usage_percent: 1.2, status: 'pass' },
        memory: {
          rss_mb: 210,
          vms_mb: 900,
          percent: 2.5,
          available_mb: 4000,
          swap_mb: 0,
          status: 'warn',
        },
        database: {
          total: 3,
          connections: { openalgo: 2, logs: 1 },
          status: 'pass',
          sizes_mb: { openalgo: 2.5, logs: 40, sandbox: 1, historify: 120 },
        },
        websocket: { total: 1, connections: {}, total_symbols: 12, status: 'pass' },
        threads: { count: 40, stuck: 0, status: 'pass' },
        processes: [],
        overall_status: 'fail',
        order_facts: {
          status: 'fail',
          gaps: [
            { mode: 'live', cause: 'order_feed_reconnected', since: new Date().toISOString() },
          ],
          running: true,
          passes: 3,
          book_reads: 3,
          book_read_failures: 1,
          book_reads_discarded: 0,
          gaps_opened: 1,
          gaps_closed: 0,
          unconfirmed_orders: 1,
        },
        records: {
          status: 'warn',
          order_logs_dropped: 2,
          order_logs_failed: 0,
          monitoring_dropped: 0,
          monitoring_lost: 0,
          monitoring_retried_batches: 1,
        },
        strategy_ticks: {
          status: 'warn',
          ticks_queued: 50,
          ticks_folded: 4,
          ticks_missed: 2,
          exits_waiting: 1,
          oldest_exit_wait_s: 3,
          exits_slow: false,
        },
        market_data: {
          status: 'warn',
          broker_feeds: [feed],
          feed_clients: { coalesced: 30, dropped: 1, skipped: 0 },
        },
      })
    )
  )
  const alert = (id: number, alert_type: string, severity: string, resolvable: boolean) => ({
    id,
    timestamp: new Date().toISOString(),
    alert_type,
    severity,
    metric_name: alert_type,
    metric_value: 1,
    threshold_value: 0,
    message: `${alert_type.replace(/_/g, ' ')}: what happened and what to do`,
    acknowledged: false,
    resolved: false,
    resolvable,
  })
  await page.route('**/health/api/alerts', (route) =>
    route.fulfill(
      json([
        alert(7, 'records_not_saved', 'warn', true),
        alert(8, 'order_facts_gap', 'fail', false),
      ])
    )
  )
  await page.route('**/health/api/held-orders', (route) =>
    route.fulfill(
      json({
        status: 'success',
        data: [
          {
            owner: 'strategy',
            id: '42',
            symbol: 'NIFTY07OCT2624500CE',
            exchange: 'NFO',
            action: 'BUY',
            quantity: 65,
            since: '2026-10-07 10:00:20',
            message: 'It may still be at the broker.',
          },
        ],
      })
    )
  )
  await page.route('**/health/api/history**', (route) => route.fulfill(json([])))
  await page.route('**/health/api/stats**', (route) => route.fulfill({ status: 500, body: '' }))
}

/** One stored workflow for the Flow editor, as GET /flow/api/workflows/7 answers. */
async function stubFlowWorkflow(page: Page) {
  const workflow = {
    id: 7,
    name: 'Opening range breakout',
    description: null,
    nodes: [
      {
        id: 'node_1',
        type: 'start',
        position: { x: 0, y: 0 },
        data: { scheduleType: 'daily', time: '09:20' },
      },
      {
        id: 'node_2',
        type: 'timeWindow',
        position: { x: 0, y: 160 },
        data: { startTime: '09:20', endTime: '15:00' },
      },
      {
        id: 'node_3',
        type: 'placeOrder',
        position: { x: -160, y: 340 },
        data: { symbol: 'SBIN', exchange: 'NSE', action: 'BUY', quantity: 1, priceType: 'MARKET' },
      },
      {
        id: 'node_4',
        type: 'log',
        position: { x: 160, y: 340 },
        data: { message: 'Outside the window', level: 'info' },
      },
    ],
    edges: [
      { id: 'e1', source: 'node_1', target: 'node_2' },
      { id: 'e2', source: 'node_2', sourceHandle: 'true', target: 'node_3' },
      { id: 'e3', source: 'node_2', sourceHandle: 'false', target: 'node_4' },
    ],
    is_active: false,
    schedule_job_id: null,
    webhook_token: null,
    webhook_secret: null,
    webhook_enabled: false,
    webhook_auth_type: 'payload',
    created_at: '2026-10-30T09:00:00',
    updated_at: '2026-10-30T09:00:00',
  }
  await page.route('**/flow/api/workflows/7', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(workflow) })
  )
  await page.route('**/flow/api/index-symbols', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ status: 'success', data: [] }),
    })
  )
}

/** The alert channels, one in each state the Alerts badges show. */
async function stubAlertChannels(page: Page) {
  const categories = [
    'orders_placed',
    'orders_modified',
    'orders_cancelled',
    'positions_closed',
    'batch_orders',
    'gtt_orders',
    'needs_you',
  ].map((id) => ({ id, label: id.replace('_', ' '), description: `Alerts for ${id}` }))
  const channel = (
    name: string,
    label: string,
    enabled: boolean,
    configured: boolean,
    ready: boolean
  ) => ({
    name,
    label,
    setup_path: `/${name}`,
    uses_webhook: name === 'slack' || name === 'discord',
    enabled,
    categories: ['orders_placed', 'positions_closed'],
    status: {
      configured,
      ready,
      detail: ready ? 'Alerts are sent here.' : 'Save a webhook address to send alerts here.',
    },
  })
  await page.route('**/alerts/channels', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        status: 'success',
        data: {
          categories,
          channels: [
            channel('telegram', 'Telegram', true, true, true),
            channel('whatsapp', 'WhatsApp', true, true, false),
            channel('slack', 'Slack', true, false, false),
            channel('discord', 'Discord', false, false, false),
          ],
        },
      }),
    })
  )
}

/** A set-up Agent whose Inbox holds an order, a question and a start that failed. */
async function stubInbox(page: Page) {
  const row = (id: number, kind: string, subject: string, text: string, card: unknown) => ({
    id,
    bot_id: null,
    conversation_id: 40 + id,
    kind,
    origin: 'check_back',
    subject,
    text,
    link: null,
    card,
    run_id: `run-${id}`,
    request_id: null,
    routine_id: null,
    state: 'open',
    expires_at: null,
    settled_at: null,
    outcome: null,
    created_at: '2026-12-07T03:51:00+00:00',
  })
  const order = {
    id: 'call-1',
    tool_call_id: 'call-1',
    tool_name: 'place_order',
    args: { symbol: 'INFY', quantity: 10 },
    missing: [],
    kind: 'order',
    summary: 'Buy 10 INFY at market.',
  }
  const question = {
    header: 'Exit',
    question: 'Hold or exit?',
    multi_select: false,
    options: [{ label: 'Hold' }, { label: 'Exit' }],
  }
  const rows = [
    row(1, 'approval', 'Look at INFY', 'Buy 10 INFY at market.', {
      source: 'api',
      requirements: [order],
    }),
    row(2, 'question', 'Check the straddle', 'Hold or exit?', { questions: [question] }),
    row(3, 'failed', 'Look at NIFTY', 'No model is set up.', null),
  ]
  const answers = {
    status: { configured: true, default_model_id: 1, model_count: 1 },
    inbox: { status: 'success', data: { rows, count: rows.length } },
  }
  // The preview answers a path it does not know with the page itself.
  await page.route('**/agent/api/**', (route) => route.fulfill({ status: 503, json: {} }))
  for (const [path, body] of Object.entries(answers)) {
    await page.route(`**/agent/api/${path}`, (route) =>
      route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) })
    )
  }
}

/** A built-in bot with an automation of each kind, one of them past its limit. */
async function stubAutomations(page: Page) {
  const own = { bot_id: null }
  const routines = [
    routine(1, own),
    routine(2, {
      ...own,
      name: 'Notices',
      kind: 'check',
      check: { type: 'url', url: 'https://example.com/notices' },
      ai_runs_per_day: 1,
    }),
    routine(3, { ...own, name: 'Fills', trigger: 'webhook', schedule: null, next_runs: [] }),
    routine(4, { ...own, name: 'Expiry look', done: true, enabled: false, next_at: null }),
  ]
  const tomorrow = new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString().slice(0, 10)
  const at = `${tomorrow}T03:50:00+00:00`
  const day = {
    routine_id: 1,
    date: tomorrow,
    times: [at],
    count: 1,
    last: at,
    skipped: 1,
    skipped_from: `${tomorrow}T04:50:00+00:00`,
    skipped_until: `${tomorrow}T04:50:00+00:00`,
  }
  const failed = routineRun({ id: 2, status: 'failed', outcome: 'No model is set up.' })
  const answers: Record<string, unknown> = {
    status: { configured: true, default_model_id: 1, model_count: 1 },
    bots: { data: [], builtin: builtinBot(), toolkits: [] },
    'bots/builtin/routines': { data: routines },
    'bots/builtin/automations': { data: { paused_all: false, on: { builtin: true } } },
    'bots/builtin/watches': { data: [] },
    'bots/builtin/check-backs': { data: [] },
    'bots/builtin/routines/calendar?*': { data: [day] },
    'routines/1/runs': { data: [routineRun(), failed] },
    'routines/preview': { data: WEEKDAYS_PREVIEW },
    'routines/send-to': { data: [] },
  }
  // The preview answers a path it does not know with the page itself.
  await page.route('**/agent/api/**', (route) => route.fulfill({ status: 503, json: {} }))
  for (const [path, body] of Object.entries(answers)) {
    await page.route(`**/agent/api/${path}`, (route) => route.fulfill({ status: 200, json: body }))
  }
}

/**
 * The sandbox charges pages with a plan, a priced trade and a report, as the
 * server answers an Indian broker (the fixture the page tests use).
 */
async function stubSandboxCharges(page: Page) {
  const success = (data: unknown) => ({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify({ status: 'success', data }),
  })
  await page.route('**/auth/csrf-token', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ csrf_token: 'e2e' }),
    })
  )
  await page.route('**/sandbox/commissions/api/settings', (route) =>
    route.fulfill(success(chargeSettings()))
  )
  await page.route('**/sandbox/commissions/api/report**', (route) =>
    route.fulfill(success(costReport()))
  )
  await page.route('**/sandbox/calculator/api/estimate', (route) =>
    route.fulfill(success(estimateFor(route.request().postDataJSON())))
  )
}

test.describe('Accessibility - signed in', () => {
  for (const theme of ['light', 'dark'] as const) {
    for (const path of SIGNED_IN_PAGES) {
      test(`${path} accessibility scan${theme === 'dark' ? ' (dark)' : ''}`, async ({ page }) => {
        await signedIn(page, theme)
        await page.goto(path)
        await page.waitForLoadState('networkidle')
        await expect(page.getByTestId('navbar-row')).toBeVisible()

        const found = [...new Set((await scan(page, wcag)).map((f) => f.id))].sort()
        expect(found).toEqual([...(KNOWN[path] ?? [])].sort())
      })
    }
  }

  // The Flow editor has no navbar (full width, its own header) and needs a
  // workflow to draw, so it is scanned with one: a schedule, a condition
  // with both branches and an order, which shows every handle colour.
  for (const theme of ['light', 'dark'] as const) {
    test(`/flow/editor with a workflow${theme === 'dark' ? ' (dark)' : ''}`, async ({ page }) => {
      await signedIn(page, theme)
      await stubFlowWorkflow(page)
      await page.goto('/flow/editor/7')
      await page.waitForLoadState('networkidle')
      await expect(page.getByRole('textbox', { name: 'Workflow name' })).toBeVisible()
      await expect(page.locator('.react-flow__node')).toHaveCount(4)

      expect(await scan(page, wcag)).toEqual([])
    })
  }

  // States the stub does not reach by itself: each master contract status
  // the dashboard shows, and the password rules once some are met.
  for (const status of ['success', 'downloading', 'pending']) {
    test(`/dashboard with the master contract ${status}`, async ({ page }) => {
      await signedIn(page)
      await page.route('**/api/master-contract/status', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({ status, message: `Master contract ${status}` }),
        })
      )
      await page.goto('/dashboard')
      await page.waitForLoadState('networkidle')

      expect(await scan(page, wcag)).toEqual([])
    })
  }

  // The Health page with what it shows when something is wrong (PROD-PAR-01):
  // amber and red checks with their reasons, alerts with Acknowledge and
  // Resolve, an unconfirmed order, and a list it could not read. The stub
  // above covers every read failing.
  for (const theme of ['light', 'dark'] as const) {
    test(`/health with failing checks, alerts and an unconfirmed order${theme === 'dark' ? ' (dark)' : ''}`, async ({
      page,
    }) => {
      await signedIn(page, theme)
      await stubHealth(page)
      await page.goto('/health')
      await page.waitForLoadState('networkidle')
      await expect(page.getByText('Unconfirmed Orders (1)')).toBeVisible()
      await expect(page.getByRole('button', { name: 'Resolve' })).toBeVisible()
      await expect(page.getByText(/Could not read the statistics/)).toBeVisible()

      expect(await scan(page, wcag)).toEqual([])
    })
  }

  // The Alerts pages with a channel in each state their badges show: on and
  // ready, on and not ready, on and needing setup, and off.
  for (const theme of ['light', 'dark'] as const) {
    for (const path of ['/alerts', '/slack']) {
      test(`${path} with a channel in each state${theme === 'dark' ? ' (dark)' : ''}`, async ({
        page,
      }) => {
        await signedIn(page, theme)
        await stubAlertChannels(page)
        await page.goto(path)
        await page.waitForLoadState('networkidle')
        await expect(page.getByText(path === '/alerts' ? 'Ready' : 'On', { exact: true })).toBeVisible()

        expect(await scan(page, wcag)).toEqual([])
      })
    }
  }

  // What waits on the trader in the Agent's Inbox: the list, and each item open.
  for (const theme of ['light', 'dark'] as const) {
    test(`/agent/inbox with an item of each kind${theme === 'dark' ? ' (dark)' : ''}`, async ({
      page,
    }) => {
      await signedIn(page, theme)
      await stubInbox(page)
      await page.goto('/agent/inbox')
      const inbox = page.getByRole('dialog', { name: 'Inbox' })
      const open = (axe: AxeBuilder) => wcag(axe).include('[role="dialog"]')
      await expect(inbox.getByRole('button', { name: /Look at INFY/ })).toBeVisible()
      expect(await scan(page, open)).toEqual([])
      for (const subject of [/Look at INFY/, /Check the straddle/, /Look at NIFTY/]) {
        await inbox.getByRole('button', { name: subject }).click()
        await expect(inbox.getByRole('button', { name: 'All items' })).toBeVisible()
        expect(await scan(page, open)).toEqual([])
        await inbox.getByRole('button', { name: 'All items' }).click()
      }
    })
  }

  // What the trader gives a bot to do by itself: the list, a card, the week and
  // the form.
  for (const theme of ['light', 'dark'] as const) {
    test(`/agent/automations with one of each kind${theme === 'dark' ? ' (dark)' : ''}`, async ({
      page,
    }) => {
      await signedIn(page, theme)
      await stubAutomations(page)
      await page.goto('/agent/automations/builtin')
      await page.getByRole('button', { name: 'Open Open check' }).click()
      await expect(page.getByText('No model is set up.')).toBeVisible()
      expect(await scan(page, wcag)).toEqual([])
      await page.keyboard.press('Escape')
      await page.getByRole('tab', { name: 'Calendar' }).click()
      await expect(page.getByRole('tab', { name: 'Calendar' })).toHaveAttribute(
        'aria-selected',
        'true'
      )
      expect(await scan(page, wcag)).toEqual([])
      await page.getByRole('button', { name: 'New automation' }).first().click()
      await page.getByRole('dialog').getByText('Check then AI', { exact: true }).click()
      await expect(page.getByLabel('Page to watch')).toBeVisible()
      expect(await scan(page, wcag)).toEqual([])
    })
  }

  // The sandbox charges pages (marketcalls/openalgo#2496) with what they show
  // once the server has answered: the brokerage plan and statutory schedule,
  // the transaction cost report, and calculator cards priced at a profit.
  const chargesViews = [
    { path: '/sandbox/commissions', ready: 'Statutory charges' },
    { path: '/sandbox/commissions?tab=report', ready: 'By segment' },
    { path: '/sandbox/calculator', ready: 'Points to breakeven' },
  ] as const
  for (const theme of ['light', 'dark'] as const) {
    for (const { path, ready } of chargesViews) {
      test(`${path} with a plan and charges${theme === 'dark' ? ' (dark)' : ''}`, async ({
        page,
      }) => {
        await signedIn(page, theme)
        await stubSandboxCharges(page)
        await page.goto(path)
        await page.waitForLoadState('networkidle')
        await expect(page.getByText(ready, { exact: true }).first()).toBeVisible()
        if (path === '/sandbox/calculator') {
          await expect(page.getByTestId('calc-equity_intraday-net')).not.toHaveText('-')
        }

        expect(await scan(page, wcag)).toEqual([])
      })
    }
  }

  // Analyzer is a look of its own, drawn once the server says the mode is on.
  for (const path of ['/dashboard', '/tools', '/profile?tab=broker', '/profile?tab=theme']) {
    test(`${path} accessibility scan (analyzer)`, async ({ page }) => {
      await signedIn(page)
      await wear(page, 'analyzer')
      await page.route('**/auth/analyzer-mode', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            status: 'success',
            data: { mode: 'analyze', analyze_mode: true },
          }),
        })
      )
      await page.goto(path)
      await page.waitForLoadState('networkidle')
      await expect(page.locator('html')).toHaveClass(/analyzer/)

      expect(await scan(page, wcag)).toEqual([])
    })
  }

  // Historify has a bar of its own in place of the app's.
  for (const width of [1280, 390]) {
    test(`/historify at ${width}, and its dialogs`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 })
      await signedIn(page)
      await page.goto('/historify')
      await page.waitForLoadState('networkidle')
      await expect(page.getByRole('tab', { name: /Watch/ })).toBeVisible()
      expect(await scan(page, wcag)).toEqual([])

      await page.getByRole('tab', { name: /Export/ }).click()
      await page.getByRole('button', { name: /Upload|Import/ }).first().click()
      await expect(page.getByLabel('Data File')).toBeVisible()
      expect(await scan(page, wcag)).toEqual([])
      await page.keyboard.press('Escape')

      await page.getByRole('tab', { name: /Sched/ }).click()
      await page.getByRole('button', { name: 'Create Schedule' }).first().click()
      await expect(page.getByLabel('Lookback Days')).toBeVisible()
      expect(await scan(page, wcag)).toEqual([])
    })
  }

  test('/profile with a new password typed', async ({ page }) => {
    await signedIn(page)
    await page.goto('/profile')
    await page.waitForLoadState('networkidle')
    await page.getByLabel('New Password', { exact: true }).fill('abcDEF12')

    expect(await scan(page, wcag)).toEqual([])
  })
})

/**
 * The sign-in side in every look: the public pages, first-time setup, and the
 * broker pages with a broker in each state their cards show.
 */
test.describe('Accessibility - the sign-in side', () => {
  const PUBLIC = ['/', '/faq', '/download', '/login', '/reset-password', '/error', '/no-such-page']
  const BROKER = ['/broker', '/broker/config', '/broker/angel/totp', '/broker/samco/auth']

  for (const look of LOOKS) {
    for (const path of PUBLIC) {
      test(`${path} accessibility scan (${look})`, async ({ page }) => {
        await wear(page, look)
        await page.goto(path)
        await page.waitForLoadState('networkidle')
        await expect(page.getByRole('heading').first()).toBeVisible()

        expect(await scan(page, wcag)).toEqual([])
      })
    }

    test(`/setup accessibility scan (${look})`, async ({ page }) => {
      await wear(page, look)
      await page.route('**/auth/check-setup', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({ status: 'success', needs_setup: true }),
        })
      )
      await page.goto('/setup')
      await page.waitForLoadState('networkidle')
      await page.getByLabel('Password', { exact: true }).fill('abcDEF12')

      expect(await scan(page, wcag)).toEqual([])
    })

    for (const path of BROKER) {
      test(`${path} accessibility scan (${look})`, async ({ page }) => {
        await signedIn(page)
        await wear(page, look)
        await page.route('**/api/broker/list', (route) =>
          route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify({ status: 'success', data: BROKERS }),
          })
        )
        await page.goto(path)
        await page.waitForLoadState('networkidle')
        await expect(page.getByRole('link').first()).toBeVisible()

        expect(await scan(page, wcag)).toEqual([])
      })
    }
  }
})

/**
 * The option tools, the strategy pages and Strategy Portfolio, each with data
 * on it: `ready` is something the page draws only from the server's answer,
 * and `press` is the button that asks for it where the page waits for one.
 */
const TOOL_VIEWS: readonly { path: string; ready: string | RegExp; press?: string }[] = [
  { path: '/optionchain', ready: 'ATM Strike' },
  { path: '/ivchart', ready: /ATM Strike/ },
  { path: '/oitracker', ready: /PCR \(Vol\)/ },
  { path: '/oirange', ready: /Strikes in range/ },
  { path: '/maxpain', ready: /PCR \(Vol\)/ },
  { path: '/straddle', ready: /Straddle Strike/ },
  { path: '/straddlepnl', ready: /Trade Log/, press: 'Simulate' },
  { path: '/volsurface', ready: 'Strikes:', press: 'Load Surface' },
  { path: '/gex', ready: 'GEX Table' },
  { path: '/strikeprofile', ready: 'Strike Profile' },
  { path: '/gammadensity', ready: 'Sigma Move' },
  { path: '/ivsmile', ready: 'IV Near ATM' },
  { path: '/oiprofile', ready: /Candles/ },
  { path: '/arbitrage', ready: 'NIFTY' },
  { path: '/strategybuilder', ready: 'Strategy Builder' },
  { path: '/strategybuilder/portfolio', ready: 'Iron condor weekly' },
  { path: '/strategy/new', ready: 'Leg Builder' },
  { path: '/strategy/7', ready: 'NIFTY short strangle' },
]

async function openTool(page: Page, { path, ready, press }: (typeof TOOL_VIEWS)[number]) {
  await stubTools(page)
  await page.goto(path)
  await page.waitForLoadState('networkidle')
  if (press) await page.getByRole('button', { name: press, exact: true }).click()
  // The volatility surface is drawn without a graphics card here, which holds
  // the page for more than the usual 5 seconds on a busy machine.
  await expect(page.locator('main').getByText(ready).first()).toBeAttached({ timeout: 20_000 })
}

test.describe('Accessibility - option tools and strategies', () => {
  for (const view of TOOL_VIEWS) {
    for (const look of LOOKS) {
      test(`${view.path} accessibility scan (${look})`, async ({ page }) => {
        await signedIn(page)
        await wear(page, look)
        await openTool(page, view)

        expect(await scan(page, wcag)).toEqual([])
      })
    }

    test(`${view.path} accessibility scan on a phone`, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 })
      await signedIn(page)
      await openTool(page, view)

      expect(await scan(page, wcag)).toEqual([])
    })
  }

  test("a strategy's webhook address", async ({ page }) => {
    await signedIn(page)
    await stubTools(page)
    await page.goto('/strategy/7')
    await page.getByRole('tab', { name: 'Webhook' }).click()
    await expect(page.getByLabel('Webhook URL (token redacted)')).toBeVisible()

    expect(await scan(page, wcag)).toEqual([])
  })
})

/** The contrast of an element's text with the grounds under it, laid one over the other. */
async function contrast(element: Locator) {
  return element.evaluate((node) => {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 1
    const context = canvas.getContext('2d', { willReadFrequently: true })
    if (!context) throw new Error('no canvas to mix colours on')
    const luminance = () => {
      const [r, g, b] = [...context.getImageData(0, 0, 1, 1).data].map((channel) => {
        const c = channel / 255
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
      })
      return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    const paint = (colour: string) => {
      context.fillStyle = colour
      context.fillRect(0, 0, 1, 1)
    }
    const grounds: string[] = []
    for (let at: Element | null = node; at; at = at.parentElement) {
      grounds.unshift(getComputedStyle(at).backgroundColor)
    }
    grounds.forEach(paint)
    const ground = luminance()
    paint(getComputedStyle(node).color)
    const text = luminance()
    return (Math.max(ground, text) + 0.05) / (Math.min(ground, text) + 0.05)
  })
}

/** The terminal's side panels; the Assistant waits for the Agent's release. */
const SIDE_PANELS = [
  'watchlist',
  'options',
  'objects',
  'alerts',
  'data',
  'scripts',
  'backtest',
  'strategies',
] as const

test.describe('Accessibility - the terminals and the Flow editor', () => {
  for (const look of LOOKS) {
    for (const panel of SIDE_PANELS) {
      test(`the terminal with its ${panel} panel (${look})`, async ({ page }) => {
        await signedIn(page)
        await wear(page, look)
        await stubTerminal(page)
        await page.addInitScript((id) => localStorage.setItem('oa-trading-panel', id), panel)
        await page.goto('/charts')
        // The rail's button names this panel, and axe checks that it is there.
        await expect(page.locator(`#oa-panel-${panel}`)).toBeVisible({ timeout: 30_000 })
        if (panel === 'strategies') await expect(page.getByText('trend.os')).toBeVisible()

        expect(await scan(page, wcag)).toEqual([])
      })
    }

    test(`/scalping accessibility scan (${look})`, async ({ page }) => {
      await signedIn(page)
      await wear(page, look)
      await stubTerminal(page)
      await page.goto('/scalping')
      await expect(page.getByRole('combobox', { name: 'Product Type' })).toBeVisible()

      expect(await scan(page, wcag)).toEqual([])
    })

    test(`the Flow editor accessibility scan (${look})`, async ({ page }) => {
      await signedIn(page)
      await wear(page, look)
      await stubTerminal(page)
      await page.goto('/flow/editor/1')
      const credit = page.getByRole('link', { name: 'React Flow attribution' })
      await expect(credit).toBeVisible()

      expect(await scan(page, wcag)).toEqual([])
      // axe gives no verdict on the credit, which the canvas lies under.
      expect(await contrast(credit)).toBeGreaterThanOrEqual(4.5)
    })
  }

  test('/scalping accessibility scan on a phone', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await signedIn(page)
    await stubTerminal(page)
    await page.goto('/scalping')
    await expect(page.getByRole('combobox', { name: 'Product Type' })).toBeVisible()

    expect(await scan(page, wcag)).toEqual([])
  })
})

/** How far from the middle of a control a tap still lands on it, up to 40px each way. */
async function touchArea(control: Locator) {
  return control.evaluate((el) => {
    const box = el.getBoundingClientRect()
    const x = box.left + box.width / 2
    const y = box.top + box.height / 2
    const hits = (dx: number, dy: number) => {
      const top = document.elementFromPoint(x + dx, y + dy)
      return top !== null && el.contains(top)
    }
    const reach = (dx: number, dy: number) => {
      let n = 0
      while (n < 40 && hits(dx * (n + 0.5), dy * (n + 0.5))) n++
      return n
    }
    return { width: reach(1, 0) + reach(-1, 0), height: reach(0, 1) + reach(0, -1) }
  })
}

test.describe('Accessibility - Mobile', () => {
  test('a switch can be tapped in a 44 by 44 area', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await signedIn(page)
    await stubTools(page)
    await page.goto('/oirange')
    const autoRefresh = page.getByRole('switch', { name: 'Auto-refresh (1m)' })
    await autoRefresh.scrollIntoViewIfNeeded()

    const area = await touchArea(autoRefresh)
    expect(area.width).toBeGreaterThanOrEqual(44)
    expect(area.height).toBeGreaterThanOrEqual(44)
  })

  test.use({ viewport: { width: 375, height: 667 } })

  test('the open menu', async ({ page }) => {
    await signedIn(page)
    await page.goto('/dashboard')
    await page.waitForLoadState('networkidle')
    await page.getByRole('button', { name: 'Toggle menu' }).click()
    await expect(page.getByRole('dialog')).toBeVisible()

    expect(await scan(page, wcag)).toEqual([])
  })

  test('mobile layout accessibility scan', async ({ page }) => {
    await page.goto('/')
    await page.waitForLoadState('networkidle')

    expect(await scan(page, wcag)).toEqual([])
  })
})
