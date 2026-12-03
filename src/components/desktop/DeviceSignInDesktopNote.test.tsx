import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { DeviceSignInDesktopNote } from './DeviceSignInDesktopNote'

const server = vi.hoisted(() => ({ get: vi.fn() }))
vi.mock('@/api/server-settings', () => ({ serverSettingsApi: server }))

function settings(lan: boolean) {
  return {
    http_host: lan ? '0.0.0.0' : '127.0.0.1',
    http_port: 5000,
    ws_host: lan ? '0.0.0.0' : '127.0.0.1',
    ws_port: 8765,
    lan_enabled: lan,
  }
}

function renderNote() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <DeviceSignInDesktopNote />
      </MemoryRouter>
    </QueryClientProvider>
  )
}

beforeEach(() => {
  server.get.mockReset()
})

// Admin, Device sign-in on the desktop: a phone reaches OpenAlgo Desktop only
// when it listens beyond this computer, so the page says how to allow it.
describe('DeviceSignInDesktopNote', () => {
  it('sends the trader to Server Settings while other devices cannot reach the app', async () => {
    server.get.mockResolvedValue(settings(false))
    renderNote()
    const link = await screen.findByRole('link', { name: 'Server Settings' })
    expect(link).toHaveAttribute('href', '/settings/server')
    const note = screen.getByTestId('device-sign-in-desktop-note').textContent
    expect(note).toContain('Allow access from other devices')
    // Desktop signs in the mobile app only (docs/mobile.md), never a TV app.
    expect(note).toContain('A phone on your network cannot reach OpenAlgo Desktop yet.')
  })

  it('leaves the reachability sentence out once other devices are allowed', async () => {
    server.get.mockResolvedValue(settings(true))
    renderNote()
    await vi.waitFor(() => expect(server.get).toHaveBeenCalled())
    await screen.findByText(/built-in ngrok address/)
    expect(screen.queryByRole('link', { name: 'Server Settings' })).not.toBeInTheDocument()
  })

  it('says what the tunnel and the lock mean for a device, even when settings cannot be read', async () => {
    server.get.mockRejectedValue(new Error('offline'))
    renderNote()
    const note = await screen.findByTestId('device-sign-in-desktop-note')
    expect(note.textContent).toContain('but not the live feed')
    expect(note.textContent).toContain('none is signed out')
    expect(screen.queryByRole('link', { name: 'Server Settings' })).not.toBeInTheDocument()
  })
})
