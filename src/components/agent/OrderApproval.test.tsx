import { screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useThemeStore } from '@/stores/themeStore'
import { renderWithQuery } from '@/test/queryRender'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import { OrderApproval } from './OrderApproval'

const smart = {
  tool_name: 'place_smart_order',
  args: {
    symbol: 'SBIN',
    exchange: 'NSE',
    action: 'BUY',
    quantity: 0,
    position_size: -500,
    product: 'MIS',
  },
  missing: [],
}

describe('OrderApproval', () => {
  beforeEach(() => client.get.mockReset())

  it('shows the order in words, not the tool name and its JSON', () => {
    renderWithQuery(
      <OrderApproval
        requirement={{
          tool_name: 'place_order',
          args: { symbol: 'SBIN', exchange: 'NSE', action: 'BUY', quantity: 10, product: 'MIS' },
          missing: [],
        }}
      />
    )
    expect(screen.getByText('Buy 10 SBIN on NSE, intraday (MIS), at market.')).toBeInTheDocument()
    expect(screen.queryByText('place_order')).not.toBeInTheDocument()
    expect(screen.queryByText(/"symbol"/)).not.toBeInTheDocument()
    expect(screen.getByText('Symbol')).toBeInTheDocument()
    expect(screen.getByText('SBIN')).toBeInTheDocument()
    expect(client.get).not.toHaveBeenCalled()
  })

  it('shows an account-wide operation with no arguments as a sentence alone', () => {
    const { container } = renderWithQuery(
      <OrderApproval requirement={{ tool_name: 'cancel_all_orders', args: {}, missing: [] }} />
    )
    expect(screen.getByText(/^Cancel every open order on the account/)).toBeInTheDocument()
    expect(container.querySelector('dl')).toBeNull()
  })

  it('shows what a smart order will send from the position held now', async () => {
    client.get.mockResolvedValue({
      data: {
        status: 'success',
        data: { held: 500, target: -500, action: 'SELL', quantity: 1000 },
      },
    })
    renderWithQuery(<OrderApproval requirement={smart} runId="run-1" />)
    expect(
      await screen.findByText('Held now: long 500. This sends Sell 1,000 to reach short 500.')
    ).toBeInTheDocument()
    expect(client.get).toHaveBeenCalledWith('/agent/api/orders/preview', {
      params: {
        run_id: 'run-1',
        symbol: 'SBIN',
        exchange: 'NSE',
        product: 'MIS',
        position_size: '-500',
        quantity: '0',
        action: 'BUY',
      },
    })
  })

  it('says when the position held cannot be read', async () => {
    client.get.mockResolvedValue({
      data: { status: 'success', data: { held: null, target: -500 } },
    })
    renderWithQuery(<OrderApproval requirement={smart} />)
    expect(await screen.findByText(/^The position held now could not be read/)).toBeInTheDocument()
  })

  // A running strategy does not hear of a close by the Agent either.
  describe('of a close', () => {
    const held = {
      kind: 'strategy',
      name: 'EMA Cross',
      strategy_id: 7,
      symbol: 'SBIN',
      exchange: 'NSE',
      product: 'MIS',
      quantity: 100,
      stage: 'holds',
    }
    const answer = (mode: string) => ({
      data: { status: 'success', mode, held: [held], unread: [] },
    })
    const close = (args: Record<string, unknown>, missing: string[] = []) => ({
      tool_name: 'close_position',
      args,
      missing,
    })
    afterEach(() => useThemeStore.setState({ appMode: 'live' }))

    it.each([
      ['live', 'live', { symbol: 'SBIN', exchange: 'NSE', product: 'MIS' }],
      ['analyzer', 'sandbox', { symbol: 'nse:sbin', exchange: '', product: 'intraday' }],
    ] as const)('names the running strategy that holds it (%s)', async (appMode, mode, args) => {
      useThemeStore.setState({ appMode })
      client.get.mockResolvedValue(answer(mode))
      renderWithQuery(<OrderApproval requirement={close(args)} />)
      expect(
        await screen.findByText(/^EMA Cross is running and still holds this position\./)
      ).toBeInTheDocument()
      expect(client.get).toHaveBeenCalledWith('/positions/running', {
        params: { mode },
        timeout: 2000,
      })
    })

    // A strategy bought it as NRML. Nubra shows it as CNC, and Motilal Oswal has no MIS there.
    it.each([
      ['CNC', []],
      ['NRML', []],
      ['MIS', ['NFO']],
    ])('names it for a carried option asked for as %s', async (product, nrml_only) => {
      const option = { symbol: 'NIFTY06OCT2622000CE', exchange: 'NFO' }
      const holds = { ...held, ...option, product: 'NRML' }
      const { data } = answer('live')
      client.get.mockResolvedValue({ data: { ...data, held: [holds], nrml_only } })
      renderWithQuery(<OrderApproval requirement={close({ ...option, product })} />)
      expect(
        await screen.findByText(/^EMA Cross is running and still holds this position\./)
      ).toBeInTheDocument()
    })

    it('names them for a close of every position', async () => {
      client.get.mockResolvedValue(answer('live'))
      renderWithQuery(
        <OrderApproval requirement={{ tool_name: 'close_all_positions', args: {}, missing: [] }} />
      )
      expect(
        await screen.findByText(/^EMA Cross is running and still holds a position\./)
      ).toBeInTheDocument()
    })

    it('says when that could not be read', async () => {
      client.get.mockResolvedValue({ data: { status: 'error' } })
      renderWithQuery(
        <OrderApproval requirement={close({ symbol: 'SBIN', exchange: 'NSE', product: 'MIS' })} />
      )
      expect(
        await screen.findByText(/^OpenAlgo could not read whether a running strategy holds this/)
      ).toBeInTheDocument()
    })

    it('asks nothing for a close that misses a detail, which is refused', () => {
      renderWithQuery(<OrderApproval requirement={close({ symbol: 'SBIN' }, ['product'])} />)
      expect(client.get).not.toHaveBeenCalled()
    })
  })
})
