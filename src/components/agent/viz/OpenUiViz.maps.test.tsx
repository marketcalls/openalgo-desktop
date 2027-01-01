/**
 * Desktop: a map that got past the check is not drawn. Its card says so in one
 * line, and its places stay readable, ranked.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import { ViewHostContext } from '@/lib/agent/viewScope'
import { OpenUiViz } from './OpenUiViz'

vi.mock('@/api/client', () => ({ webClient: { post: vi.fn(), put: vi.fn() } }))
vi.mock('@/lib/MarketDataManager', () => import('@/test/marketDataHarness'))

const NO_MAP = 'Maps are not shown in OpenAlgo Desktop.'

function draw(part: string) {
  const markup = [
    'root = Dashboard([lead])',
    'lead = Section("", [Row([c, t])])',
    `c = Card("Exports", [${part}], "half")`,
    't = Card("Beside it", [Leaderboard(["Steel"], [7])], "half")',
  ].join('\n')
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <ViewHostContext.Provider value={{ conversationId: 7 }}>
        <OpenUiViz markup={markup} view="0123456789ab" />
      </ViewHostContext.Provider>
    </QueryClientProvider>
  )
}

/** Each ranked row of the map's card, as it reads. */
function rows(container: HTMLElement): string {
  const card = [...container.querySelectorAll('.openui-dashboard-card')].find((each) =>
    each.textContent?.includes('Exports')
  )
  return card?.textContent ?? ''
}

describe('a map in a dashboard', () => {
  beforeAll(async () => {
    await import('./dashboardView')
  }, 120_000)

  it.each(['world', 'us'])(
    'of the %s by country or state is its rows, and no shape',
    async (at) => {
      const names = at === 'world' ? '["India", "Nepal", "Bhutan"]' : '["Texas", "Ohio", "Iowa"]'
      const { container } = draw(`GeoMap("${at}", ${names}, [41, -12, null], "percent")`)
      expect(await screen.findByText(NO_MAP)).toBeInTheDocument()
      const text = rows(container)
      for (const name of JSON.parse(names)) expect(text).toContain(name)
      expect(text).toMatch(/41(\.0)?%/)
      expect(text).toMatch(/[-\u2212]12(\.0)?%/)
      // The place without a value is named, and no zero stands for it.
      expect(text).toContain(`1 row couldn’t be drawn: ${JSON.parse(names)[2]}`)
      expect(container.querySelector('svg[aria-label^="Map"]')).toBeNull()
      expect(container.textContent).not.toContain('Loading map')
      expect(screen.getByText('Steel')).toBeInTheDocument()
    }
  )

  it('of places is their names with their kind, and their values', async () => {
    const { container } = draw(
      'PointMap("world", ["Mumbai", "Pune"], [19.1, 18.5], [72.9, 73.9], [410, 90], "number", null, null, ["Port", "Plant"])'
    )
    expect(await screen.findByText(NO_MAP)).toBeInTheDocument()
    const text = rows(container)
    for (const shown of ['Mumbai (Port)', '410', 'Pune (Plant)', '90'])
      expect(text).toContain(shown)
    expect(container.querySelector('svg[aria-label^="Map"]')).toBeNull()
  })

  it('without places is the line alone', async () => {
    const { container } = draw('GeoMap("world", [], [])')
    expect(await screen.findByText(NO_MAP)).toBeInTheDocument()
    expect(rows(container)).toBe(`Exports${NO_MAP}`)
  })
})
