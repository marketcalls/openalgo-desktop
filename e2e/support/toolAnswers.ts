import type { Page } from '@playwright/test'

/**
 * Server answers for the option tools, the strategy pages and Strategy
 * Portfolio, just large enough that every control, table and figure strip is
 * on the page: a scan of an empty page cannot see a table that the keyboard
 * cannot scroll.
 */

const SPOT = 26142.35
const ATM = 26150
const STRIKES = Array.from({ length: 41 }, (_, i) => ATM + (i - 20) * 50)
const EXPIRIES = ['29-DEC-26', '05-JAN-27', '28-JAN-27']
const LOT = 65

const HEAD = {
  status: 'success',
  underlying: 'NIFTY',
  exchange: 'NFO',
  spot_price: SPOT,
  futures_price: 26188.4,
  lot_size: LOT,
  atm_strike: ATM,
  expiry_date: '29DEC26',
  oi_unit: 'units',
}
const TOTALS = {
  total_ce_oi: 4_100_000,
  total_pe_oi: 4_300_000,
  pcr_oi: 1.05,
  pcr_volume: 0.94,
}

const option = (strike: number, type: 'CE' | 'PE') => ({
  symbol: `NIFTY29DEC26${strike}${type}`,
  label: strike === ATM ? 'ATM' : 'OTM1',
  ltp: 118.2,
  bid: 118,
  ask: 118.4,
  bid_qty: 1300,
  ask_qty: 975,
  open: 110,
  high: 130,
  low: 100,
  prev_close: 112,
  volume: 5_200_000,
  oi: 820_000,
  lotsize: LOT,
  tick_size: 0.05,
  implied_volatility: 11.8,
  delta: type === 'CE' ? 0.5 : -0.5,
  gamma: 0.0011,
  theta: -12.4,
  vega: 13.1,
})

const BAND = {
  sigma_move: 212.4,
  one_sigma_low: 25930,
  one_sigma_high: 26355,
  two_sigma_low: 25717,
  two_sigma_high: 26567,
}

const START = 1_766_461_500
const bars = <T>(make: (time: number, i: number) => T) =>
  Array.from({ length: 30 }, (_, i) => make(START + i * 60, i))

const straddleBar = (time: number, i: number) => ({
  time,
  spot: SPOT + i,
  atm_strike: ATM,
  ce_price: 118,
  pe_price: 124,
  straddle: 242 - i * 0.1,
  synthetic_future: SPOT + 12,
})

const simulatedTrade = (i: number, type: string) => ({
  time: START + i * 60,
  type,
  strike: ATM,
  ce_price: 118.2,
  pe_price: 124.1,
  straddle: 242.3,
  spot: SPOT,
  leg_pnl: 669.5,
  cumulative_pnl: 669.5,
})

const contract = (expiry: string) => ({
  symbol: `NIFTY${expiry.replaceAll('-', '')}FUT`,
  exchange: 'NFO',
  expiry,
  lotsize: LOT,
  tick_size: 0.05,
})
const PAIR = {
  id: 'NIFTY-nn',
  underlying: 'NIFTY',
  exchange: 'NFO',
  type: 'near-next',
  near: contract('29-DEC-26'),
  far: contract('28-JAN-27'),
}

const SAVED_LEG = {
  id: 'a',
  segment: 'OPTION',
  side: 'SELL',
  lots: 1,
  lotSize: LOT,
  expiry: '29DEC26',
  strike: 26400,
  optionType: 'CE',
  price: 71.2,
  iv: 12,
  active: true,
  symbol: 'NIFTY29DEC2626400CE',
}
const SAVED_STRATEGY = {
  id: 1,
  watchlist: 'mytrades',
  name: 'Iron condor weekly',
  underlying: 'NIFTY',
  exchange: 'NFO',
  expiry: '29DEC26',
  legs: [SAVED_LEG],
  notes: null,
  created_at: '2026-12-01T09:00:00Z',
  updated_at: '2026-12-21T09:00:00Z',
}

const STRATEGY = {
  id: 7,
  name: 'NIFTY short strangle',
  strategy_kind: 'batch',
  direction: 'both',
  universe_tab: 'weekly_monthly',
  underlying: 'NIFTY',
  underlying_exchange: 'NSE_INDEX',
  strategy_type: 'intraday',
  entry_time: '09:35',
  exit_time: '15:15',
  product: 'NRML',
  pricetype: 'MARKET',
  overall_sl_mtm: 5000,
  overall_target_mtm: 8000,
  lock_profit: { mode: 'lock_and_trail', if_profit_reaches: 3000, lock_profit: 1500, trail_step: 500 },
  trail_sl_to_entry: true,
  scheduler: {
    enabled: true,
    days: ['MON', 'TUE'],
    start_time: '09:35',
    auto_stop_time: '15:15',
    default_mode: 'sandbox',
  },
  live_enabled: false,
  webhook_locked: false,
  webhook_ip_allowlist: null,
  daily_loss_limit_inr: 10000,
  status: 'stopped',
  current_run_id: null,
  created_at: '2026-12-01T09:00:00Z',
  updated_at: '2026-12-21T09:00:00Z',
  last_finalized_run: null,
  legs: [
    {
      id: 1,
      segment: 'options',
      position: 'S',
      lots: 1,
      option_type: 'CE',
      strike_mode: 'atm',
      atm_offset: 'OTM2',
      strike: null,
      expiry: 'weekly',
      sl_pts: 30,
      target_pts: 60,
      trail: { x: 10, y: 5 },
      risk_unit: 'points',
    },
  ],
}

const success = (data: unknown) => ({ status: 'success', data })

/** The answer to each path; one that is not here is left to the caller's other routes. */
const ANSWERS: Readonly<Record<string, unknown>> = {
  // The tools ask with the trader's OpenAlgo API key, so this session has one.
  '/auth/session-status': {
    status: 'success',
    logged_in: true,
    authenticated: true,
    broker: 'angel',
    username: 'e2e',
    active_sessions: 1,
    api_key: 'e2e',
  },
  '/auth/csrf-token': { csrf_token: 'e2e' },
  '/api/broker/capabilities': success({
    broker_name: 'angel',
    broker_type: 'IN_stock',
    supported_exchanges: ['NSE', 'BSE', 'NFO', 'BFO', 'MCX', 'NSE_INDEX', 'BSE_INDEX'],
    leverage_config: false,
  }),
  '/api/websocket/apikey': { status: 'success', api_key: 'e2e' },
  '/search/api/underlyings': { status: 'success', underlyings: ['BANKNIFTY', 'NIFTY'] },
  '/search/api/expiries': { status: 'success', expiries: EXPIRIES },
  '/api/v1/expiry': success(EXPIRIES),
  '/api/v1/optionchain': {
    status: 'success',
    underlying: 'NIFTY',
    underlying_symbol: 'NIFTY',
    underlying_exchange: 'NSE_INDEX',
    underlying_ltp: SPOT,
    underlying_prev_close: 26071.1,
    expiry_date: '29DEC26',
    atm_strike: ATM,
    forward_price: 26158.2,
    forward_source: 'atm_pair',
    greeks_included: true,
    chain: STRIKES.map((strike) => ({
      strike,
      ce: option(strike, 'CE'),
      pe: option(strike, 'PE'),
    })),
  },
  '/gex/api/gex-data': {
    ...HEAD,
    ...TOTALS,
    total_ce_gex: 9000,
    total_pe_gex: 9400,
    total_net_gex: -400,
    chain: STRIKES.map((strike) => ({
      strike,
      ce_oi: 820_000,
      pe_oi: 860_000,
      ce_gamma: 0.0011,
      pe_gamma: 0.0011,
      ce_gex: 902,
      pe_gex: 946,
      net_gex: -44,
    })),
  },
  '/gammadensity/api/gamma-data': {
    ...HEAD,
    forward_price: 26158.2,
    atm_iv: 12.14,
    atm_iv_source: 'assumed',
    estimated_iv_legs: 3,
    pricing_reference: 'forward',
    dte_days: 6.2,
    interest_rate: 0,
    peak_intraday_strike: ATM,
    peak_expiry_strike: 26200,
    ...BAND,
    intraday_band: BAND,
    expiry_band: BAND,
    chain: STRIKES.map((strike) => ({
      strike,
      ce_oi: 820_000,
      pe_oi: 860_000,
      iv: 12,
      density_intraday: 0.5,
      density_expiry: 0.6,
    })),
  },
  '/ivsmile/api/iv-smile-data': {
    ...HEAD,
    forward_price: 26158.2,
    forward_source: 'atm_pair',
    atm_iv: 12.1,
    skew: 1.42,
    chain: STRIKES.map((strike) => ({ strike, ce_iv: 11.8, pe_iv: 12.2 })),
  },
  '/oitracker/api/oi-data': {
    ...HEAD,
    ...TOTALS,
    chain: STRIKES.map((strike) => ({ strike, ce_oi: 820_000, pe_oi: 860_000 })),
  },
  '/oitracker/api/maxpain': {
    ...HEAD,
    ...TOTALS,
    max_pain_strike: 26100,
    pain_data: STRIKES.map((strike) => ({
      strike,
      ce_pain: 3e8,
      pe_pain: 2e8,
      total_pain: 5e8,
      total_pain_cr: 50,
    })),
  },
  '/oiprofile/api/profile-data': {
    ...HEAD,
    futures_symbol: 'NIFTY29DEC26FUT',
    interval: '5m',
    candles: bars((time) => ({
      timestamp: time,
      open: SPOT,
      high: SPOT + 14,
      low: SPOT - 17,
      close: SPOT + 5,
      volume: 90000,
    })),
    oi_chain: STRIKES.map((strike) => ({
      strike,
      ce_oi: 820_000,
      pe_oi: 860_000,
      ce_oi_change: 4000,
      pe_oi_change: -3000,
    })),
  },
  '/ivchart/api/iv-data': success({
    underlying: 'NIFTY',
    underlying_ltp: SPOT,
    atm_strike: ATM,
    ce_symbol: `NIFTY29DEC26${ATM}CE`,
    pe_symbol: `NIFTY29DEC26${ATM}PE`,
    interval: '5m',
    series: (['CE', 'PE'] as const).map((option_type) => ({
      symbol: `NIFTY29DEC26${ATM}${option_type}`,
      option_type,
      strike: ATM,
      iv_data: bars((time) => ({
        time,
        iv: 11.9,
        delta: 0.5,
        gamma: 0.0011,
        theta: -12,
        vega: 13,
        option_price: 118,
        underlying_price: SPOT,
        forward_price: SPOT + 14,
        forward_source: 'atm_pair',
      })),
    })),
  }),
  '/straddle/api/straddle-data': success({
    underlying: 'NIFTY',
    underlying_ltp: SPOT,
    expiry_date: '29DEC26',
    interval: '1m',
    days_to_expiry: 6,
    series: bars(straddleBar),
  }),
  '/straddlepnl/api/lotsize': { status: 'success', lotsize: LOT },
  '/straddlepnl/api/simulate': success({
    underlying: 'NIFTY',
    underlying_ltp: SPOT,
    expiry_date: '29DEC26',
    interval: '1m',
    days_to_expiry: 6,
    adjustment_points: 50,
    lot_size: LOT,
    lots: 1,
    quantity: LOT,
    pnl_series: bars((time, i) => ({
      ...straddleBar(time, i),
      pnl: i * 5,
      entry_strike: ATM,
      adjustments: 0,
    })),
    trades: bars((_, i) => simulatedTrade(i, i === 0 ? 'ENTRY' : 'ADJUSTMENT')),
    summary: { total_pnl: 1664, total_adjustments: 1, max_pnl: 2260, min_pnl: -540 },
  }),
  '/volsurface/api/surface-data': success({
    underlying: 'NIFTY',
    underlying_ltp: SPOT,
    atm_strike: ATM,
    strikes: STRIKES,
    expiries: EXPIRIES.map((date) => ({ date, dte: 6, forward_price: SPOT })),
    surface: EXPIRIES.map(() => STRIKES.map(() => 12)),
  }),
  '/arbitrage/api/universe': success({
    pairs: [PAIR],
    symbols: [PAIR.near, PAIR.far].map(({ symbol, exchange }) => ({ symbol, exchange })),
    counts: { underlyings: 1, pairs: 1, symbols: 2 },
    generated_at: '2026-12-23T04:00:00Z',
  }),
  '/strategy/api/strategies': { data: [STRATEGY] },
  '/strategy/api/strategies/7': success(STRATEGY),
}

const INTERVALS = success({
  seconds: [],
  minutes: ['1m', '5m', '15m'],
  hours: ['1h'],
  intervals: ['1m', '5m', '15m'],
})

const TOOL_PATHS = new RegExp(
  `^/(${[
    'auth',
    'api',
    'search',
    'gex',
    'gammadensity',
    'ivsmile',
    'ivchart',
    'oitracker',
    'oiprofile',
    'straddle',
    'straddlepnl',
    'volsurface',
    'arbitrage',
    'strategy',
    'strategy-portfolio',
  ].join('|')})/`
)

/** The option tools and the strategy pages with something on them. */
export async function stubTools(page: Page) {
  await page.route(
    (url) => TOOL_PATHS.test(url.pathname),
    (route) => {
      const { pathname, searchParams } = new URL(route.request().url())
      const answer = pathname.endsWith('/api/intervals')
        ? INTERVALS
        : pathname.startsWith('/strategy/api/strategies/7/')
          ? success([])
          : /strategy.?portfolio/i.test(pathname)
            ? {
                status: 'success',
                items: searchParams.get('watchlist') === 'simulation' ? [] : [SAVED_STRATEGY],
              }
            : ANSWERS[pathname]
      if (answer === undefined || !['xhr', 'fetch'].includes(route.request().resourceType())) {
        return route.fallback()
      }
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(answer),
      })
    }
  )
}
