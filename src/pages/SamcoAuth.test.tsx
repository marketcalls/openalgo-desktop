import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/authStore'
import SamcoAuth from './SamcoAuth'

afterEach(() => {
  vi.unstubAllGlobals()
})

// Desktop extension of web 504d150bc8 (#2646, BrokerTOTP.test.tsx 'stays and
// says to reload when the session could not be loaded'): Samco's card also
// signs in without a page reload, so it says so when the session could not be
// read rather than reporting a connection whose orders stay disabled.
describe('SamcoAuth after Samco accepts the connection', () => {
  it('says to reload when the session could not be loaded', async () => {
    useAuthStore.setState({
      user: null,
      apiKey: null,
      isAuthenticated: false,
      apiKeyChecked: false,
    })
    const asked: string[] = []
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string) => {
        asked.push(url)
        return {
          ok: url !== '/auth/session-status',
          json: async () =>
            url === '/auth/csrf-token' ? { csrf_token: 'tok' } : { status: 'success' },
        }
      })
    )
    render(
      <MemoryRouter>
        <SamcoAuth />
      </MemoryRouter>
    )
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }))
    expect(await screen.findByText(/could not load the session/i)).toBeInTheDocument()
    expect(screen.queryByText(/Session token generated/)).not.toBeInTheDocument()
    expect(asked).not.toContain('/samco/ip-status')
  })
})
