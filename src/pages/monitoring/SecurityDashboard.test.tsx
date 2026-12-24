import { afterEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, userEvent } from '@/test/test-utils'
import SecurityDashboard from './SecurityDashboard'

const http = vi.hoisted(() => ({
  autoBan: true,
  /** The addresses the server fails to answer. */
  failing: new Set<string>(),
  get: vi.fn(async (url: string) => {
    if (http.failing.has(url)) throw new Error('Request failed with status code 500')
    if (url === '/security/api/data') {
      return {
        data: {
          banned_ips: [],
          suspicious_ips: [],
          api_abuse_ips: [],
          security_settings: {
            auto_ban_enabled: http.autoBan,
            '404_threshold': 100,
            '404_ban_duration': 0,
            api_threshold: 100,
            api_ban_duration: 0,
            repeat_offender_limit: 2,
          },
        },
      }
    }
    if (url === '/security/stats') {
      return {
        data: {
          total_bans: 0,
          permanent_bans: 0,
          temporary_bans: 0,
          suspicious_ips: 0,
          near_threshold: 0,
        },
      }
    }
    return { data: { status: 'success', attempts: [], sessions: [], current_session_id: null } }
  }),
}))

vi.mock('@/api/client', () => ({
  webClient: { get: http.get, post: vi.fn() },
}))

describe('Security Dashboard', () => {
  // docs-47: the Repeat Limit makes only the bans entered on this page
  // permanent; an automatic ban always expires (G3). The help said it
  // applied to every ban.
  it('says the Repeat Limit applies to the bans entered on the page', async () => {
    render(<SecurityDashboard />)
    expect(
      await screen.findByText(
        /for the bans you enter on this page\. Automatic bans always expire\./
      )
    ).toBeInTheDocument()
  })

  afterEach(() => {
    http.autoBan = true
    http.failing.clear()
  })

  // Review of 1.0.15, L2: it read "0 IPs currently banned" over the built-in
  // thresholds, and Save would have stored those over the trader's own.
  it('says the bans and the settings are not known, and offers no Save, until they are read', async () => {
    http.failing.add('/security/api/data')
    render(<SecurityDashboard />)

    expect(
      await screen.findByText(
        'The lists and the settings are not known: OpenAlgo could not read them.'
      )
    ).toBeInTheDocument()
    // The three lists and the settings.
    expect(screen.getAllByText('Not known: OpenAlgo could not read this')).toHaveLength(4)
    expect(screen.queryByText(/IPs currently banned/)).toBeNull()
    expect(screen.queryByText('No banned IPs')).toBeNull()
    expect(screen.queryByRole('spinbutton', { name: /^404 Error Threshold/ })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Save Settings' })).toBeNull()

    http.failing.clear()
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    expect(await screen.findByRole('button', { name: 'Save Settings' })).toBeEnabled()
    expect(screen.getByText('0 IPs currently banned')).toBeInTheDocument()
    expect(screen.queryByText(/not known/i)).toBeNull()
  })

  it('takes an answer without the settings for a read that failed', async () => {
    http.get.mockImplementationOnce(async () => ({ data: { status: 'success' } }) as never)
    render(<SecurityDashboard />)
    expect(await screen.findByText(/^The lists and the settings are not known/)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Save Settings' })).toBeNull()
  })

  it('shows -- for counts it could not read', async () => {
    http.failing.add('/security/stats')
    render(<SecurityDashboard />)
    expect(
      await screen.findByText('The counts are not known: OpenAlgo could not read them.')
    ).toBeInTheDocument()
    expect(await screen.findByText('0 IPs currently banned')).toBeInTheDocument()
    expect(screen.getByText('Total Bans').parentElement).toHaveTextContent('Total Bans--')
  })

  it('never shows sign-ins and sessions it could not read as none', async () => {
    http.failing.add('/security/api/login-activity').add('/security/api/active-sessions')
    const user = userEvent.setup()
    render(<SecurityDashboard />)
    await user.click(await screen.findByRole('tab', { name: 'Login Activity' }))
    expect(screen.getByText(/^The login attempts are not known/)).toBeInTheDocument()
    expect(screen.queryByText(/login attempts recorded/)).toBeNull()

    http.failing.clear()
    await user.click(screen.getByRole('button', { name: 'Refresh' }))
    expect(await screen.findByText('0 login attempts recorded')).toBeInTheDocument()

    // Rows read earlier stay, with when they were read.
    http.failing.add('/security/api/login-activity')
    await user.click(screen.getByRole('button', { name: 'Refresh' }))
    expect(await screen.findByText(/^The login attempts are as read at .* failed\.$/)).toBeVisible()

    await user.click(screen.getByRole('tab', { name: 'Active Sessions' }))
    expect(screen.getByText(/^The active sessions are not known/)).toBeInTheDocument()
    expect(screen.queryByText('No active sessions')).toBeNull()
  })

  it('names the ban fields and the threshold fields', async () => {
    render(<SecurityDashboard />)
    expect(await screen.findByRole('spinbutton', { name: /^404 Error Threshold/ })).toHaveValue(100)
    for (const name of [/^Invalid API Threshold/, /^Repeat Offender Limit/]) {
      expect(screen.getByRole('spinbutton', { name })).toBeInTheDocument()
    }
    for (const name of [/^404 Ban Duration/, /^API Ban Duration/, 'Ban duration']) {
      expect(screen.getByRole('combobox', { name })).toBeInTheDocument()
    }
    for (const name of ['IP Address', 'Reason', 'Host or domain']) {
      expect(screen.getByRole('textbox', { name })).toBeInTheDocument()
    }
  })

  it('takes the dimmed threshold fields out of keyboard reach while Auto-Ban is off', async () => {
    http.autoBan = false
    render(<SecurityDashboard />)
    const field = await screen.findByLabelText(/^404 Error Threshold/)
    expect(field.closest('[inert]')).not.toBeNull()
    fireEvent.click(screen.getByRole('switch', { name: 'Auto-Ban' }))
    expect(field.closest('[inert]')).toBeNull()
  })
})
