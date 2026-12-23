import type { Page } from '@playwright/test'
import { stubTools } from './toolAnswers'

/**
 * Server answers for the charting terminal, the scalping terminal and the Flow
 * editor: an API key, so that they draw at all, and enough in each side panel
 * to have a row to look at.
 */

const run = (file: string, mode: 'live' | 'sandbox') => ({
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
  started_at: '2026-12-23T09:20:00+05:30',
  log: null,
})

const ANSWERS: Record<string, unknown> = {
  '/api/websocket/apikey': { status: 'success', api_key: 'e2e' },
  '/api/websocket/config': { status: 'success', websocket_url: 'ws://127.0.0.1:9' },
  '/watchlist/api/lists': {
    status: 'success',
    data: [
      {
        id: 1,
        name: 'Fit',
        position: 0,
        items: [{ id: 1, symbol: 'SBIN', exchange: 'NSE', position: 0 }],
      },
    ],
  },
  '/openscript/runner/status': {
    status: 'success',
    running: [run('orb.os', 'live'), run('trend.os', 'sandbox')],
    scheduled: [],
    settings: [],
  },
  '/flow/api/workflows/1': {
    status: 'success',
    id: 1,
    name: 'Morning order',
    description: '',
    is_active: false,
    nodes: [
      {
        id: 'start',
        type: 'start',
        position: { x: 0, y: 0 },
        data: { scheduleType: 'daily', time: '09:20' },
      },
      {
        id: 'order',
        type: 'placeOrder',
        position: { x: 0, y: 160 },
        data: { symbol: 'SBIN', exchange: 'NSE', action: 'BUY', quantity: 1 },
      },
    ],
    edges: [{ id: 'edge', source: 'start', target: 'order' }],
  },
}

export async function stubTerminal(page: Page) {
  await stubTools(page)
  await page.routeWebSocket(/socket\.io|127\.0\.0\.1:9/, (socket) => socket.close())
  await page.route(
    (url) => url.pathname in ANSWERS,
    (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(ANSWERS[new URL(route.request().url()).pathname]),
      })
  )
}
