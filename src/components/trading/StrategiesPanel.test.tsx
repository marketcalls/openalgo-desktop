import { beforeEach, describe, expect, it, vi } from 'vitest'
import { overview, type RunningStrategy } from '@/api/openscriptRunner'
import { useThemeStore } from '@/stores/themeStore'
import { render, screen, within } from '@/test/test-utils'
import { StrategiesPanel } from './StrategiesPanel'

const build = vi.hoisted(() => ({ edition: 'desktop' as 'desktop' | 'server' | null }))

vi.mock('@/lib/edition', () => ({ useEdition: () => build.edition }))
vi.mock('@/api/openscriptRunner', async (original) => ({
  ...(await original<typeof import('@/api/openscriptRunner')>()),
  overview: vi.fn(),
  strategyPositions: vi.fn(async () => ({ raw: { status: 'success', data: [] } })),
}))
vi.mock('@/lib/trading/openscriptFiles', async (original) => ({
  ...(await original<typeof import('@/lib/trading/openscriptFiles')>()),
  listScripts: async () => [],
}))
vi.mock('@/hooks/useOrderEventRefresh', () => ({ useOrderEventRefresh: () => {} }))
vi.mock('@/hooks/useLivePrice', () => ({
  useLivePrice: (rows: unknown[]) => ({ data: rows, isLive: false }),
}))

function run(file: string, mode: 'live' | 'sandbox'): RunningStrategy {
  return {
    id: file,
    deployment: file,
    file,
    state: 'running',
    symbol: 'SBIN',
    exchange: 'NSE',
    interval: '5m',
    product: 'MIS',
    mode,
    pid: null,
    started_at: new Date().toISOString(),
    log: null,
  }
}

async function show(...running: RunningStrategy[]) {
  vi.mocked(overview).mockResolvedValue({ running, scheduled: [], settings: [], log_dir: null })
  render(<StrategiesPanel getChartContext={() => null} />)
  if (running.length > 0) await screen.findByText(running[0].file)
}

/** The row of one deployment: its name and everything under it. */
const rowOf = (file: string) =>
  within(screen.getByText(file).closest('.border-b.border-grid') as HTMLElement)

beforeEach(() => {
  build.edition = 'desktop'
  useThemeStore.setState({ appMode: 'live' })
})

describe('the side of a running strategy', () => {
  it.each(['live', 'analyzer'] as const)(
    'is the one it was started on, with the app in %s mode',
    async (appMode) => {
      useThemeStore.setState({ appMode })
      await show(run('real.os', 'live'), run('trial.os', 'sandbox'))

      expect(rowOf('real.os').getByText('Live')).toHaveAttribute(
        'title',
        'Started in live mode: its orders go to your broker'
      )
      expect(rowOf('trial.os').getByText('Analyzer')).toHaveAttribute(
        'title',
        'Started in analyzer mode: its orders go to the sandbox'
      )
      // One plate for each run and none for the app's present mode.
      expect(screen.getAllByText(/^(Live|Analyzer)$/)).toHaveLength(2)
    }
  )

  it('says nothing about a process, which a run here is not', async () => {
    await show(run('real.os', 'live'))
    expect(rowOf('real.os').getByText('SBIN NSE 5m MIS')).toBeInTheDocument()
    expect(screen.queryByText(/pid/)).not.toBeInTheDocument()
  })
})

describe('the note on where a run lives', () => {
  const note = () => screen.getByText(/^Pause ends a strategy/).textContent

  it('speaks of the app on the desktop', async () => {
    await show()
    expect(note()).toContain('before it does. A run lives in a hidden window of OpenAlgo')
    expect(note()).toContain('quitting OpenAlgo')
    expect(note()).toContain('as they are. A run trades on the side it was started on')
  })

  it('speaks of the server on a server', async () => {
    build.edition = 'server'
    await show()
    expect(note()).toContain('A run lives in the OpenAlgo server')
    expect(note()).toContain('restarting or updating the server, pauses every run')
    expect(note()).not.toMatch(/hidden window|quitting/)
  })

  it('claims neither before the build is known', async () => {
    build.edition = null
    await show()
    expect(note()).not.toMatch(/hidden window|quitting|the server/)
    expect(note()).toContain('signing out pauses every run')
  })
})
