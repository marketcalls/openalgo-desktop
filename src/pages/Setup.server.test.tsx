import { afterEach, describe, expect, it, vi } from 'vitest'
import { resetEditionForTests } from '@/lib/edition'
import { fireEvent, render, screen, waitFor } from '@/test/test-utils'
import Setup from './Setup'

// Server (docs/server-build.md, W6): the account is created in the browser
// with the one-time setup link the installer printed, /setup#<token>. The
// page takes the token out of the address bar at once and sends it in the
// form's body; without it the page says how to get a link.

const TOKEN = `${'A'.repeat(20)}-_${'b'.repeat(21)}`

function serve(edition: 'server' | 'desktop', setupReply?: { status: number; body: unknown }) {
  const posted: FormData[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      const json = (body: unknown, status = 200) =>
        new Response(JSON.stringify(body), {
          status,
          headers: { 'content-type': 'application/json' },
        })
      if (url === '/auth/app-info') return json({ status: 'success', edition })
      if (url === '/auth/check-setup') return json({ status: 'success', needs_setup: true })
      if (url === '/auth/csrf-token') return json({ csrf_token: 'tok' })
      if (url === '/setup') {
        posted.push(init?.body as FormData)
        const reply = setupReply ?? { status: 200, body: { status: 'success' } }
        return json(reply.body, reply.status)
      }
      return json({}, 404)
    })
  )
  return posted
}

function fillAndSubmit() {
  fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'trader' } })
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'trader@example.com' } })
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'Secret@123' } })
  fireEvent.change(screen.getByLabelText('Confirm Password'), {
    target: { value: 'Secret@123' },
  })
  fireEvent.click(screen.getByRole('button', { name: /create account/i }))
}

afterEach(() => {
  vi.unstubAllGlobals()
  resetEditionForTests()
  window.history.replaceState(null, '', '/')
})

describe('Setup page on the server', () => {
  it('asks for the setup link when it was opened without one', async () => {
    serve('server')
    window.history.replaceState(null, '', '/setup')
    render(<Setup />)
    expect(await screen.findByText('sudo openalgo-ctl setup-link')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /create account/i })).toBeNull()
  })

  it('takes the token out of the address bar and sends it with the account', async () => {
    const posted = serve('server')
    window.history.replaceState(null, '', `/setup#${TOKEN}`)
    render(<Setup />)
    expect(window.location.hash).toBe('')
    expect(window.location.href).not.toContain(TOKEN)
    await screen.findByRole('button', { name: /create account/i })
    await waitFor(() => expect(screen.queryByText('sudo openalgo-ctl setup-link')).toBeNull())
    fillAndSubmit()
    await waitFor(() => expect(posted).toHaveLength(1))
    expect(posted[0].get('setup_token')).toBe(TOKEN)
    expect(posted[0].get('username')).toBe('trader')
  })

  it('shows why the server refused the link', async () => {
    const expired =
      'This setup link has expired. Connect to the server over SSH and run sudo openalgo-ctl setup-link for a new one.'
    serve('server', { status: 403, body: { status: 'error', message: expired } })
    window.history.replaceState(null, '', `/setup#${TOKEN}`)
    render(<Setup />)
    await screen.findByRole('button', { name: /create account/i })
    fillAndSubmit()
    expect(await screen.findByText(expired)).toBeInTheDocument()
  })
})

describe('Setup page on the desktop', () => {
  it('keeps the form and sends no token', async () => {
    const posted = serve('desktop')
    window.history.replaceState(null, '', '/setup')
    render(<Setup />)
    await screen.findByRole('button', { name: /create account/i })
    fillAndSubmit()
    await waitFor(() => expect(posted).toHaveLength(1))
    expect(posted[0].get('setup_token')).toBeNull()
    expect(screen.queryByText('sudo openalgo-ctl setup-link')).toBeNull()
  })
})
