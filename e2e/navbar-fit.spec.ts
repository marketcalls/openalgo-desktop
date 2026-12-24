import { expect, type Page, test } from '@playwright/test'
import { stubTerminal } from './support/terminalAnswers'

/**
 * The bar over every page has overflowed twice (web issues #1384 and #1507):
 * its row is laid out with fixed spacing, so whether what it holds fits
 * depends on how wide the font happens to render it. This spec asserts the
 * invariant directly rather than trusting a measurement: the row must never
 * be wider than the space it has.
 *
 * Desktop: both navigation styles (Profile > Theme) are held to it, the page
 * title bar beside the side rail and the row of text tabs; the web's spec
 * covers the style a trader starts with.
 *
 * These run against `vite preview` with no backend, so the session endpoint is
 * stubbed; everything else is allowed to fail, which AuthSync already
 * tolerates. The update status is stubbed with a newer release, so the update
 * badge takes its room in the bar too.
 */

type NavStyle = 'rail' | 'top'

const SESSION_STATUS = {
  status: 'success',
  logged_in: true,
  authenticated: true,
  broker: 'angel',
  username: 'e2e',
  active_sessions: 1,
}

const UPDATE_STATUS = {
  status: 'success',
  data: {
    current_version: '1.0.15',
    state: 'available',
    message: null,
    progress: null,
    offer: {
      version: '1.0.99',
      notes: null,
      published_at: '2026-12-20T10:00:00Z',
      release_url: 'https://github.com/marketcalls/openalgo-desktop/releases/tag/e2e',
    },
    package: 'mac_app',
    can_install: true,
    manual_reason: null,
    releases_url: 'https://github.com/marketcalls/openalgo-desktop/releases',
    checked_at: '2026-12-20T10:00:00Z',
  },
}

async function signedIn(page: Page, nav: NavStyle) {
  await page.addInitScript((style) => {
    // The theme store's persisted choice, as a trader who picked the style has it.
    localStorage.setItem(
      'openalgo-theme',
      JSON.stringify({
        state: { mode: 'light', color: 'magenta', appMode: 'live', nav: style },
        version: 1,
      })
    )
  }, nav)
  await page.route('**/auth/session-status', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(SESSION_STATUS),
    })
  )
  await page.route('**/api/update/status', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(UPDATE_STATUS),
    })
  )
}

/** Phone widths, and widths either side of every breakpoint the bar reacts to. */
const WIDTHS = [
  360, 390, 639, 640, 768, 1023, 1024, 1279, 1280, 1366, 1440, 1470, 1535, 1536, 1728, 1920,
]

for (const nav of ['rail', 'top'] as const) {
  test.describe(`The bar fits the space it has (${nav})`, () => {
    for (const width of WIDTHS) {
      test(`does not overflow at ${width}px`, async ({ page }) => {
        await signedIn(page, nav)
        await page.setViewportSize({ width, height: 900 })
        await page.goto('/dashboard')

        const row = page.getByTestId('navbar-row')
        await expect(row).toBeVisible()

        const { scrollWidth, clientWidth } = await row.evaluate((el) => ({
          scrollWidth: el.scrollWidth,
          clientWidth: el.clientWidth,
        }))

        expect(
          scrollWidth,
          `navbar row is ${scrollWidth - clientWidth}px wider than its ${clientWidth}px of space`
        ).toBeLessThanOrEqual(clientWidth)
      })
    }

    test('keeps the right-hand controls inside the bar at the tightest width', async ({ page }) => {
      await signedIn(page, nav)
      // 1280 is the worst case: every text tab is in the bar from here.
      await page.setViewportSize({ width: 1280, height: 900 })
      await page.goto('/dashboard')

      const row = page.getByTestId('navbar-row')
      await expect(row).toBeVisible()

      // When the row overflows it is the controls on the right, not the nav
      // items, that get pushed past the edge -- so measure those.
      const overhang = await row.evaluate((el) => {
        const right = el.getBoundingClientRect().right
        const controls = el.lastElementChild
        if (!controls) return 0
        return Math.round(controls.getBoundingClientRect().right - right)
      })

      expect(overhang, `right-hand controls hang ${overhang}px past the bar`).toBeLessThanOrEqual(1)
    })

    test('shows the text labels from xl up, which is what needs the room', async ({ page }) => {
      await signedIn(page, nav)
      await page.setViewportSize({ width: 1280, height: 900 })
      await page.goto('/dashboard')

      await expect(page.getByTestId('navbar-row')).toBeVisible()
      await expect(page.getByRole('link', { name: 'Dashboard', exact: true })).toBeVisible()
    })

    test('shows the update badge, which is part of what needs the room', async ({ page }) => {
      await signedIn(page, nav)
      await page.setViewportSize({ width: 1280, height: 900 })
      await page.goto('/dashboard')

      await expect(
        page.getByRole('button', { name: 'OpenAlgo Desktop 1.0.99 is available' })
      ).toBeVisible()
    })
  })
}

/** Pages that draw their own header in place of the app's bar. */
const OWN_HEADERS = ['/trading', '/flow/editor/1', '/playground', '/historify']

test.describe('The update badge on a page with its own header', () => {
  for (const path of OWN_HEADERS) {
    for (const width of [360, 768, 1280, 1640]) {
      test(`${path} at ${width}px`, async ({ page }) => {
        await signedIn(page, 'rail')
        await stubTerminal(page)
        await page.setViewportSize({ width, height: 900 })
        await page.goto(path)

        const badge = page.getByRole('button', { name: 'OpenAlgo Desktop 1.0.99 is available' })
        await expect(badge).toBeInViewport({ ratio: 1, timeout: 30_000 })
        // The room it takes pushes nothing past the edge.
        const account = page.getByRole('button', { name: /^Open (user|profile) menu$/ })
        await expect(account).toBeInViewport({ ratio: 1 })
        expect(
          await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)
        ).toBeLessThanOrEqual(0)

        // A click lands only on what nothing covers, and it covers no neighbour.
        await account.click({ trial: true })
        await badge.click()
        await expect(page.getByRole('dialog')).toContainText('You have version 1.0.15.')
      })
    }
  }
})
