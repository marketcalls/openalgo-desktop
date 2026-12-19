/**
 * Desktop: the entry of the OpenScript runner page (`openscript-runner.html`),
 * which the app opens in a hidden window for each live run.
 */

import { runSession } from './session'
import { httpTransport, readFragment } from './transport'

async function main(): Promise<void> {
  const found = readFragment(window.location.hash)
  if (found === null) return
  // Keep the hidden page from being suspended where the platform would
  // otherwise do so: a pending Web Lock is held for the life of the run.
  void navigator.locks
    ?.request(`openscript-runner-${found.run}`, () => new Promise<void>(() => undefined))
    .catch(() => undefined)

  await runSession(
    httpTransport(found.run, found.token),
    async () => (await import('openalgo-script')).loadText,
    {
      onSpec: (spec) => {
        document.title = `OpenScript ${spec.run.file}`
      },
    }
  )
}

void main()
