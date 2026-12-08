import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/authStore'
import { useBrokerStore } from '@/stores/brokerStore'
import { useThemeStore } from '@/stores/themeStore'
import SamcoAuth from './SamcoAuth'

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

// Desktop extension of web 504d150bc8 (#2646, BrokerTOTP.test.tsx 'stays and
// says to reload when the session could not be loaded'): Samco's card also
// signs in without a page reload, so it says so when the session could not be
// read rather than reporting a connection whose orders stay disabled.
describe('SamcoAuth after Samco accepts the connection', () => {
  // The other outcome, as BrokerTOTP.test.tsx 'goes to the dashboard once the
  // session is loaded' pins it on the web: with the session read, the page
  // reports the connection, holds the API key and checks the static IP.
  it('reports the connection and checks the static IP once the session is loaded', async () => {
    useAuthStore.setState({
      user: null,
      apiKey: null,
      isAuthenticated: false,
      apiKeyChecked: false,
    })
    vi.spyOn(useBrokerStore.getState(), 'fetchCapabilities').mockResolvedValue()
    vi.spyOn(useThemeStore.getState(), 'syncAppMode').mockResolvedValue()
    const asked: string[] = []
    const session = { status: 'success', authenticated: true, logged_in: true, user: 'trader' }
    const ip = {
      status: 'success',
      src_ip: '203.0.113.7',
      primary_ip: '203.0.113.7',
      secondary_ip: '',
      matches: true,
      matched_as: 'primary',
      message: 'ok',
      dashboard_url: 'https://tradeapi.samco.in/app/login',
    }
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string) => {
        asked.push(url)
        return {
          ok: true,
          json: async () =>
            url === '/auth/csrf-token'
              ? { csrf_token: 'tok' }
              : url === '/auth/session-status'
                ? { ...session, broker: 'samco', api_key: 'KEY-1' }
                : url === '/samco/ip-status'
                  ? ip
                  : { status: 'success' },
        }
      })
    )
    render(
      <MemoryRouter>
        <SamcoAuth />
      </MemoryRouter>
    )
    await userEvent.click(screen.getByRole('button', { name: 'Connect' }))
    expect(await screen.findByText(/Session token generated/)).toBeInTheDocument()
    expect(await screen.findByText('primary')).toBeInTheDocument()
    expect(asked).toContain('/samco/ip-status')
    expect(useAuthStore.getState().apiKey).toBe('KEY-1')
    expect(screen.queryByText(/could not load the session/i)).not.toBeInTheDocument()
  })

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
