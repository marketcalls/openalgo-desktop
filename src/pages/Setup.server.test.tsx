import { afterEach, describe, expect, it, vi } from 'vitest'
import { resetEditionForTests } from '@/lib/edition'
import { fireEvent, render, screen, waitFor } from '@/test/test-utils'
import Setup from './Setup'

// Server (docs/server-build.md, W6): as on the web, the first visitor fills
// in the setup form. An instance that asks for its one-time setup link
// (/setup#<token>) says so in /auth/check-setup; then the page takes the
// token out of the address bar at once and sends it in the form's body, and
// without it says how to get a link.

const TOKEN = `${'A'.repeat(20)}-_${'b'.repeat(21)}`

interface Serve {
  /** Null: `/auth/app-info` answers with an error. */
  edition: 'server' | 'desktop' | null
  /** Whether the server instance asks for its setup link. */
  link?: boolean
  setupReply?: { status: number; body: unknown }
}

function serve({ edition, link = false, setupReply }: Serve) {
  const posted: FormData[] = []
  const asked: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      asked.push(url)
      const json = (body: unknown, status = 200) =>
        new Response(JSON.stringify(body), {
          status,
          headers: { 'content-type': 'application/json' },
        })
      if (url === '/auth/app-info') {
        return edition ? json({ status: 'success', edition }) : json({ status: 'error' }, 502)
      }
      if (url === '/auth/check-setup') {
        const reply: Record<string, unknown> = { status: 'success', needs_setup: true }
        if (edition === 'server') reply.needs_setup_link = link
        return json(reply)
      }
      if (url === '/auth/csrf-token') return json({ csrf_token: 'tok' })
      if (url === '/setup') {
        posted.push(init?.body as FormData)
        const reply = setupReply ?? { status: 200, body: { status: 'success' } }
        return json(reply.body, reply.status)
      }
      return json({}, 404)
    })
  )
  return { posted, asked }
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
  it('shows the plain form to the first visitor when the instance asks for no link', async () => {
    const { posted, asked } = serve({ edition: 'server' })
    window.history.replaceState(null, '', '/setup')
    render(<Setup />)
    // The form is shown once the instance said it asks for no link.
    await waitFor(() => expect(asked).toContain('/auth/check-setup'))
    await screen.findByRole('button', { name: /create account/i })
    expect(screen.queryByText('sudo openalgo-ctl setup-link')).toBeNull()
    fillAndSubmit()
    await waitFor(() => expect(posted).toHaveLength(1))
    expect(posted[0].get('setup_token')).toBeNull()
    expect(posted[0].get('username')).toBe('trader')
  })

  it('asks for the setup link when the instance asks for one and it was opened without one', async () => {
    serve({ edition: 'server', link: true })
    window.history.replaceState(null, '', '/setup')
    render(<Setup />)
    expect(await screen.findByText('sudo openalgo-ctl setup-link')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /create account/i })).toBeNull()
  })

  it('takes the token out of the address bar and sends it with the account', async () => {
    const { posted } = serve({ edition: 'server', link: true })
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

  it('still sends the token when the page could not learn which build it is on', async () => {
    const { posted, asked } = serve({ edition: null, link: true })
    window.history.replaceState(null, '', `/setup#${TOKEN}`)
    render(<Setup />)
    await screen.findByRole('button', { name: /create account/i })
    await waitFor(() => expect(asked).toContain('/auth/app-info'))
    fillAndSubmit()
    await waitFor(() => expect(posted).toHaveLength(1))
    expect(posted[0].get('setup_token')).toBe(TOKEN)
  })

  it('shows why the server refused the link', async () => {
    const expired =
      'This setup link has expired. Connect to the server over SSH and run sudo openalgo-ctl setup-link for a new one.'
    serve({
      edition: 'server',
      link: true,
      setupReply: { status: 403, body: { status: 'error', message: expired } },
    })
    window.history.replaceState(null, '', `/setup#${TOKEN}`)
    render(<Setup />)
    await screen.findByRole('button', { name: /create account/i })
    fillAndSubmit()
    expect(await screen.findByText(expired)).toBeInTheDocument()
  })
})

describe('Setup page on the desktop', () => {
  it('keeps the form, sends no token and asks nothing about a link', async () => {
    const { posted, asked } = serve({ edition: 'desktop' })
    window.history.replaceState(null, '', '/setup')
    render(<Setup />)
    await screen.findByRole('button', { name: /create account/i })
    fillAndSubmit()
    await waitFor(() => expect(posted).toHaveLength(1))
    expect(posted[0].get('setup_token')).toBeNull()
    expect(screen.queryByText('sudo openalgo-ctl setup-link')).toBeNull()
    expect(asked).not.toContain('/auth/check-setup')
  })
})
