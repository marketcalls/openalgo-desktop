import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@/test/test-utils'
import Login from './Login'

// Server (docs/server-build.md, W6): two-factor sign-in is required, and
// the authenticator is set up on the server's terminal (openalgo-server
// setup), never at a browser sign-in. A right password to an account with
// no authenticator is refused with the command to run.

const ON_THE_SERVER =
  "Two-factor sign-in is not set up for this account. Connect to the server over SSH and run sudo openalgo-ctl setup (add the instance's name if the server runs more than one) to set it up with an authenticator app, then sign in here."

function serve() {
  const asked: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      asked.push(url)
      const json = (body: unknown, status = 200) =>
        new Response(JSON.stringify(body), {
          status,
          headers: { 'content-type': 'application/json' },
        })
      if (url === '/auth/check-setup') return json({ needs_setup: false })
      if (url === '/auth/session-status') {
        return json({ status: 'success', authenticated: false, logged_in: false })
      }
      if (url === '/auth/csrf-token') return json({ csrf_token: 'tok' })
      if (url === '/auth/login') return json({ status: 'error', message: ON_THE_SERVER }, 403)
      return json({}, 404)
    })
  )
  return asked
}

beforeEach(() => {
  window.history.pushState({}, '', '/login')
})

afterEach(() => {
  vi.unstubAllGlobals()
  window.history.pushState({}, '', '/')
})

describe('An account with no authenticator on the server', () => {
  it('names the command and sets nothing up in the browser', async () => {
    const asked = serve()
    render(<Login />)
    fireEvent.change(await screen.findByLabelText('Username'), { target: { value: 'trader' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'Secret@123' } })
    fireEvent.click(screen.getByRole('button', { name: /sign in/i }))
    expect(await screen.findByText(ON_THE_SERVER)).toBeInTheDocument()
    expect(screen.getByLabelText('Password')).toBeInTheDocument()
    expect(screen.queryByLabelText('Code from the app')).toBeNull()
    expect(asked.some((u) => u.includes('totp-setup'))).toBe(false)
    expect(window.location.pathname).toBe('/login')
  })
})
