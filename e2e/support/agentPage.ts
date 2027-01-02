import AxeBuilder from '@axe-core/playwright'
import { expect, type Page } from '@playwright/test'
import { stubAgent } from './agentAnswers'

/** Opening the Agent page with made-up answers, and reading it with axe. */

export type Look = 'light' | 'dark'

interface Opened {
  width: number
  look?: Look
  /** What the server answers besides, or instead of, `stubAgent`'s own. */
  answers?: Record<string, unknown>
}

/** Open `path` in a window this wide, signed in and with every answer stubbed. */
export async function openAgent(
  page: Page,
  path: string,
  { width, look = 'light', answers }: Opened
) {
  await page.addInitScript(
    (state) => localStorage.setItem('openalgo-theme', JSON.stringify({ state, version: 1 })),
    { mode: look, color: 'magenta', appMode: 'live', nav: 'rail' }
  )
  await page.route('**/auth/session-status', (route) =>
    route.fulfill({
      status: 200,
      json: {
        status: 'success',
        logged_in: true,
        authenticated: true,
        broker: 'angel',
        username: 'e2e',
        active_sessions: 1,
      },
    })
  )
  await stubAgent(page, answers)
  await page.setViewportSize({ width, height: 812 })
  await page.goto(path)
}

export async function expectAccessible(page: Page) {
  const { violations } = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze()
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(' | ')}`)).toEqual([])
}
