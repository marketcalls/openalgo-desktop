import { render, screen, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/authStore'
import { FullWidthLayout } from './FullWidthLayout'
import { Layout } from './Layout'

// The chrome around the page is not what these tests are about.
vi.mock('./AppChrome', () => ({
  AppChrome: ({ children }: { children: ReactNode }) => <>{children}</>,
}))

vi.mock('@/components/socket/SocketProvider', () => ({
  SocketProvider: ({ children }: { children: ReactNode }) => (
    <div data-testid="socket">{children}</div>
  ),
}))
vi.mock('@/components/agent/AgentEvents', () => ({ AgentEvents: () => <i>agent events</i> }))
vi.mock('@/components/desktop/ModeSync', () => ({ ModeSync: () => null }))
vi.mock('@/components/desktop/UpdateNotice', () => ({ UpdateNotice: () => null }))

// Desktop: a signed-in trader with no broker logged in lands on Select
// Broker directly; one who is not signed in lands on the sign-in page.

function at(path: string, full = false) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route element={full ? <FullWidthLayout /> : <Layout />}>
          <Route path="/dashboard" element={<div>dashboard</div>} />
          <Route path="/charts" element={<div>trading</div>} />
        </Route>
        <Route path="/login" element={<div>sign-in page</div>} />
        <Route path="/broker" element={<div>select broker page</div>} />
      </Routes>
    </MemoryRouter>
  )
}

afterEach(() => {
  useAuthStore.setState({ user: null, isAuthenticated: false, apiKey: null })
})

describe('app layout guards', () => {
  it.each([
    ['/dashboard', false],
    ['/charts', true],
  ])('send %s to sign-in when not signed in', (path, full) => {
    useAuthStore.setState({ user: null, isAuthenticated: false })
    at(path, full)
    expect(screen.getByText('sign-in page')).toBeInTheDocument()
  })

  it.each([
    ['/dashboard', false],
    ['/charts', true],
  ])('send %s straight to Select Broker when no broker is logged in', (path, full) => {
    // As AuthSync stores a signed-in session without a broker.
    useAuthStore.setState({
      user: { username: 'trader', broker: null, isLoggedIn: false, loginTime: null },
      isAuthenticated: false,
    })
    at(path, full)
    expect(screen.getByText('select broker page')).toBeInTheDocument()
  })
})

describe('the Agent on every page', () => {
  it.each([
    ['/dashboard', false],
    ['/charts', true],
  ])('is heard of on %s, over the one connection', (path, full) => {
    useAuthStore.setState({
      user: { username: 'trader', broker: 'zerodha', isLoggedIn: true, loginTime: null },
      isAuthenticated: true,
    })
    at(path, full)
    expect(within(screen.getByTestId('socket')).getAllByText('agent events')).toHaveLength(1)
  })
})
