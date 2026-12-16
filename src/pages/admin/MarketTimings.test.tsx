/**
 * The Market Timings page describes the sessions in force from 7 December
 * 2026 (web openalgo#2727): F&O to 15:45, index futures and options stopping
 * at 15:30 on their expiry day, and the cash closing auction before the
 * post-close session.
 */
import { describe, expect, it, vi } from 'vitest'
import { render, screen } from '@/test/test-utils'
import MarketTimings from './MarketTimings'

vi.mock('@/api/admin', () => ({
  adminApi: {
    getTimings: vi.fn().mockResolvedValue({
      status: 'success',
      data: [],
      market_status: [],
      today_timings: [],
      today: '2026-12-15',
      exchanges: [],
    }),
  },
}))

describe('Market Timings, About section', () => {
  it('gives the F&O close and the expiring index cut-off', async () => {
    render(<MarketTimings />)
    expect(await screen.findByText('Normal market: 09:15 - 15:45')).toBeInTheDocument()
    expect(
      screen.getByText('Index futures and options stop at 15:30 on their expiry day')
    ).toBeInTheDocument()
    expect(screen.queryByText('Same timings as equity markets')).not.toBeInTheDocument()
  })

  it('gives the cash closing auction and the post-close session', async () => {
    render(<MarketTimings />)
    expect(
      await screen.findByText('Closing auction for stocks with derivatives: 15:30 - 15:45')
    ).toBeInTheDocument()
    expect(screen.getByText('Post-close session: 15:50 - 16:00')).toBeInTheDocument()
  })
})
