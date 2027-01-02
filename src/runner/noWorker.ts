/**
 * Desktop: `lib/trading/backtestWorker` in the server build's engine bundle
 * (`vite.runner-embedded.config.ts`), where a script job has a thread of its own and
 * there is no worker to start. Without it the bundle's build would also write the
 * worker's file, which nothing loads.
 */

export function workersAvailable(): boolean {
  return false
}

export function runOnWorker(): Promise<never> {
  return Promise.reject(new Error('there is no worker here'))
}
