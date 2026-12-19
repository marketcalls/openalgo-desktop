import { afterEach, describe, expect, it, vi } from 'vitest'
import { render, screen } from '@/test/test-utils'
import Setup from './Setup'

// Server (docs/server-build.md, W6): the account is created on the
// server's command line; the setup page says how instead of its form.

function serve(onCommandLine: boolean) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      if (url === '/auth/check-setup') {
        return new Response(
          JSON.stringify({
            status: 'success',
            needs_setup: true,
            setup_on_command_line: onCommandLine,
          })
        )
      }
      return new Response('{}', { status: 404 })
    })
  )
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('Setup page', () => {
  it('names the command on the server and offers no form', async () => {
    serve(true)
    render(<Setup />)
    expect(
      await screen.findByText('openalgo-server setup --data <your data folder>')
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /create account/i })).toBeNull()
    expect(screen.queryByLabelText('Password')).toBeNull()
  })

  it('keeps the form on the desktop', async () => {
    serve(false)
    render(<Setup />)
    expect(await screen.findByRole('button', { name: /create account/i })).toBeInTheDocument()
    expect(screen.queryByText(/openalgo-server setup/)).toBeNull()
  })
})
