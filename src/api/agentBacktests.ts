/**
 * One kept backtest of the signed-in trader, through
 * `server/routes/agent/backtests.rs`. Another trader's run reads as a missing one.
 */

import { webClient } from './client'

/** A run's own address is the last part of `/agent/backtests/<run>`. */
export async function readBacktestRun(run: string): Promise<Record<string, unknown>> {
  const { data } = await webClient.get<Record<string, unknown>>(
    `/agent/api/backtests/${encodeURIComponent(run)}`
  )
  return data
}
