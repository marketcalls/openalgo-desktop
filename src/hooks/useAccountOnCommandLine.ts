import { useEffect, useState } from 'react'

/**
 * The OpenAlgo server creates its account (`openalgo-server setup`) and
 * starts it fresh (`openalgo-server reset`) on the server's command line
 * only; no browser can (docs/server-build.md, W6). `/auth/check-setup`
 * says so in `setup_on_command_line`. False on the desktop, and until the
 * answer arrives.
 */
export function useAccountOnCommandLine(): boolean {
  const [onCommandLine, setOnCommandLine] = useState(false)
  // react-doctor-disable-next-line react-doctor/no-fetch-in-effect -- runs once on mount (no dependencies, so no stale reply can land), drops the reply after unmount through `current`, and reads the body only for an OK status
  useEffect(() => {
    let current = true
    fetch('/auth/check-setup', { credentials: 'include' })
      .then((r) => (r.ok ? r.json() : null))
      .then((data: { setup_on_command_line?: unknown } | null) => {
        if (current && data?.setup_on_command_line === true) setOnCommandLine(true)
      })
      .catch(() => {})
    return () => {
      current = false
    }
  }, [])
  return onCommandLine
}
