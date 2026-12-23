import { render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { BROKER_COUNT } from '@/lib/brokerCatalog'
import Home from './Home'

function renderHome() {
  return render(
    <MemoryRouter>
      <Home />
    </MemoryRouter>
  )
}

describe('Home', () => {
  beforeEach(() => {
    // The footer asks for the version; a signed-out visitor gets no reply worth showing.
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 401, json: () => ({}) }))
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('keeps the approved hero copy', () => {
    renderHome()

    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(
      'Your PersonalTrading Platform'
    )
    expect(
      // Desktop: on the trader's own computer; the web says self-hosted.
      screen.getByText(
        'A modern trading terminal on your own computer, built for the next decade. Open source and community driven.'
      )
    ).toBeInTheDocument()
    expect(
      screen.getByText(
        `Chart, trade and automate across ${BROKER_COUNT} brokers, with AI agents built in.`
      )
    ).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Login' })).toHaveAttribute('href', '/login')
  })

  it('lists the integrations in their five groups and order', () => {
    renderHome()

    const list = screen.getByRole('heading', { name: 'Integrates With' }).nextElementSibling
    if (!(list instanceof HTMLElement)) throw new Error('the integrations list is missing')
    const groups = within(list)
      .getAllByRole('term')
      .map((term) => term.textContent)
    expect(groups).toEqual(['Trading platforms', 'SDK', 'Digital assistants', 'Agents', 'Alerts'])

    const names = within(list)
      .getAllByRole('definition')
      .map((definition) =>
        within(definition)
          .getAllByRole('listitem')
          .map((item) => item.textContent)
      )
    expect(names).toEqual([
      [
        'Amibroker',
        'TradingView',
        'GoCharting',
        'MetaTrader',
        'NinjaTrader',
        'ChartInk',
        'Excel',
        'Google Sheets',
      ],
      ['Python', 'Node.js', 'Java', '.NET', 'Go', 'Rust', 'R', 'MATLAB', 'MQL5', 'NinjaScript'],
      ['OpenClaw', 'Hermes Agent', 'GrokBot', 'N8N', 'OpenBot'],
      ['Claude Code', 'OpenCode', 'Codex', 'Antigravity', 'Grok Build'],
      ['Telegram', 'WhatsApp', 'Slack', 'Discord'],
    ])
  })

  // Parity D-55; config/scope.test.ts ties the node count to the palette.
  it('has the Flow desk third, saying what Flow does in one sentence', () => {
    renderHome()
    const title = screen.getByRole('heading', { level: 3, name: 'No-code strategy builder' })
    expect(title.nextElementSibling?.tagName).toBe('P')
    expect(title.nextElementSibling?.textContent).toBe(
      'Flow is a drag-and-drop canvas: wire 63 node types from triggers to indicators, conditions and orders, then activate it to run on its own.'
    )
    // Third of the six desks, as on the web: after charting, before options.
    const desks = screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)
    expect(desks.slice(0, 6)).toEqual([
      'Self-hosted algo trading',
      'Charting platform',
      'No-code strategy builder',
      'Options trading platform',
      'Scalping platform',
      'Sandbox testing',
    ])
  })
})
