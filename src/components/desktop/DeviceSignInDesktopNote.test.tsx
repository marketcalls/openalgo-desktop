import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { DeviceSignInDesktopNote } from './DeviceSignInDesktopNote'

const server = vi.hoisted(() => ({ get: vi.fn() }))
const build = vi.hoisted(() => ({ edition: 'desktop' as 'desktop' | 'server' | null }))
vi.mock('@/api/server-settings', () => ({ serverSettingsApi: server }))
vi.mock('@/lib/edition', () => ({ useEdition: () => build.edition }))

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
  build.edition = 'desktop'
})

// Admin, Device sign-in on the desktop: a phone reaches OpenAlgo Desktop only
// when it listens beyond this computer, so the page says how to allow it.
describe('DeviceSignInDesktopNote', () => {
  it('sends the trader to Server Settings while other devices cannot reach the app', async () => {
    server.get.mockResolvedValue(settings(false))
    renderNote()
    const link = await screen.findByRole('link', { name: 'Server Settings' })
    expect(link).toHaveAttribute('href', '/settings/server')
    expect(screen.getByTestId('device-sign-in-desktop-note').textContent).toContain(
      'Allow access from other devices'
    )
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

  it('on a server gives its own address, and no switch or tunnel it does not have', () => {
    build.edition = 'server'
    renderNote()
    const note = screen.getByTestId('device-sign-in-desktop-note').textContent
    expect(note).toContain(window.location.origin)
    expect(note).toContain('none is signed out')
    expect(note).not.toMatch(/cannot reach|Allow access from other devices|ngrok|OpenAlgo Desktop/)
    expect(server.get).not.toHaveBeenCalled()
  })

  it('says nothing until it knows which build it is on', () => {
    build.edition = null
    renderNote()
    expect(screen.queryByTestId('device-sign-in-desktop-note')).not.toBeInTheDocument()
  })
})
