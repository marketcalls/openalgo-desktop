import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@/test/test-utils'
import Login from './Login'

// Server (docs/server-build.md, W6): two-factor sign-in is required, and
// the first sign-in after setup or a reset sets up the authenticator
// before any page opens.

const FAKE_SEED = 'ABCDEFGHIJKLMNOP'

function serve(opts: { seed?: { status: number; body: Record<string, unknown> } }) {
  const confirms: Record<string, unknown>[] = []
  const answers = [
    { status: 401, body: { status: 'error', message: 'Invalid TOTP code.' } },
    { status: 200, body: { status: 'success', redirect: '/broker' } },
  ]
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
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
      if (url === '/auth/login') {
        return json({ status: 'totp_setup_required', message: 'Set up two-factor sign-in first.' })
      }
      if (url === '/auth/login/totp-setup' && init?.method === 'POST') {
        confirms.push(JSON.parse(String(init.body)))
        const next = answers.shift() ?? answers[answers.length - 1]
        return json(next.body, next.status)
      }
      if (url === '/auth/login/totp-setup') {
        const seed = opts.seed ?? {
          status: 200,
          body: { status: 'success', qr_code: 'cXI=', totp_secret: FAKE_SEED },
        }
        return json(seed.body, seed.status)
      }
      return json({}, 404)
    })
  )
  return confirms
}

async function signIn() {
  fireEvent.change(await screen.findByLabelText('Username'), { target: { value: 'trader' } })
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'Secret@123' } })
  fireEvent.click(screen.getByRole('button', { name: /sign in/i }))
}

beforeEach(() => {
  window.history.pushState({}, '', '/login')
})

afterEach(() => {
  vi.unstubAllGlobals()
  window.history.pushState({}, '', '/')
})

describe('Two-factor setup at the first sign-in', () => {
  it('shows the setup code and signs in only after a right first code', async () => {
    const confirms = serve({})
    render(<Login />)
    await signIn()
    expect(await screen.findByText(FAKE_SEED)).toBeInTheDocument()
    expect(screen.getByAltText('Authenticator setup code')).toHaveAttribute(
      'src',
      'data:image/png;base64,cXI='
    )
    expect(window.location.pathname).toBe('/login')

    const code = screen.getByLabelText('Code from the app')
    fireEvent.change(code, { target: { value: '000000' } })
    fireEvent.click(screen.getByRole('button', { name: 'Turn on two-factor sign-in' }))
    expect(await screen.findByText('Invalid TOTP code.')).toBeInTheDocument()
    expect(window.location.pathname).toBe('/login')

    fireEvent.change(screen.getByLabelText('Code from the app'), { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'Turn on two-factor sign-in' }))
    await waitFor(() => expect(window.location.pathname).toBe('/broker'))
    expect(confirms).toEqual([{ totp_code: '000000' }, { totp_code: '123456' }])
  })

  it('goes back to the password when the pending sign-in has expired', async () => {
    serve({
      seed: {
        status: 401,
        body: { status: 'error', message: 'Login session expired. Please sign in again.' },
      },
    })
    render(<Login />)
    await signIn()
    expect(
      await screen.findByText('Login session expired. Please sign in again.')
    ).toBeInTheDocument()
    expect(screen.getByLabelText('Password')).toHaveValue('')
    expect(window.location.pathname).toBe('/login')
  })
})
