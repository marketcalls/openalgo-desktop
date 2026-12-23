import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { showToast } from '@/utils/toast'

const api = vi.hoisted(() => ({
  getOAuthClients: vi.fn(),
  getMCPAudit: vi.fn(),
  getMCPSettings: vi.fn(),
  updateMCPSettings: vi.fn(),
  triggerMCPKillSwitch: vi.fn(),
}))

vi.mock('@/api/admin', () => ({ adminApi: api }))
vi.mock('@/utils/toast', () => ({
  showToast: { error: vi.fn(), success: vi.fn(), info: vi.fn(), warning: vi.fn() },
}))

import RemoteMcp from './RemoteMcp'

describe('Remote MCP page', () => {
  beforeEach(() => {
    localStorage.clear()
    api.getOAuthClients.mockResolvedValue({
      mcp_enabled: true,
      clients: [],
      summary: { pending: 0, approved: 0, revoked: 0 },
    })
    api.getMCPAudit.mockResolvedValue({ data: [], total_in_window: 0 })
    api.getMCPSettings.mockResolvedValue({
      status: 'success',
      settings: {
        http_enabled: false,
        public_url: '',
        mcp_url: '',
        require_approval: true,
        write_scope_enabled: true,
        remote_write_enabled: false,
      },
    })
  })

  // Security review S-15: the approval setting is stored but nothing on the
  // desktop reads it yet, so the page says so instead of implying it works.
  it('says the client approval setting has no effect yet', async () => {
    render(
      <MemoryRouter>
        <RemoteMcp />
      </MemoryRouter>
    )
    expect(await screen.findByText(/so this setting has no effect/i)).toBeInTheDocument()
    // No connector approval or twin approval exists to promise.
    const text = document.body.textContent ?? ''
    for (const untrue of ['waits below', 'needs no second approval', 'register a connector']) {
      expect(text, untrue).not.toContain(untrue)
    }
  })

  function renderPage() {
    return render(
      <MemoryRouter>
        <RemoteMcp />
      </MemoryRouter>
    )
  }

  it('names every switch for a screen reader', async () => {
    renderPage()
    expect(await screen.findByRole('switch', { name: 'Remote MCP enabled' })).toBeInTheDocument()
    expect(screen.getAllByRole('switch').map((s) => s.getAttribute('aria-label'))).toEqual([
      'Remote MCP enabled',
      'Auto-approve hosted clients',
      'Allow order placement (write:orders)',
      'Allow order placement through Remote MCP',
    ])
    for (const name of ['Scope', 'Outcome']) {
      expect(screen.getByRole('combobox', { name })).toBeInTheDocument()
    }
  })

  // docs-9: the desktop applies a save at once; the web's "restart the
  // service" toast and banner said otherwise.
  it('applies a save at once and never asks for a restart', async () => {
    api.updateMCPSettings.mockResolvedValue({
      status: 'success',
      restart_required: false,
      settings_pending: {
        http_enabled: true,
        public_url: '',
        mcp_url: '',
        require_approval: true,
        write_scope_enabled: false,
      },
    })
    renderPage()
    expect(await screen.findByText('Currently disabled')).toBeInTheDocument()
    expect(screen.getByText('Remote MCP is currently disabled')).toBeInTheDocument()
    fireEvent.click(screen.getAllByRole('switch')[0])
    fireEvent.click(screen.getByRole('button', { name: /save changes/i }))
    await waitFor(() =>
      expect(showToast.success).toHaveBeenCalledWith('Saved. The new settings apply now.', 'admin')
    )
    expect(await screen.findByText('Currently enabled')).toBeInTheDocument()
    expect(screen.queryByText('Remote MCP is currently disabled')).toBeNull()
    expect(document.body.textContent).not.toMatch(/restart/i)
    expect(localStorage.getItem('mcp_restart_pending_settings')).toBeNull()
  })

  it('clears a restart note an earlier version left behind', async () => {
    localStorage.setItem(
      'mcp_restart_pending_settings',
      JSON.stringify({
        http_enabled: true,
        public_url: '',
        mcp_url: '',
        require_approval: true,
        write_scope_enabled: true,
      })
    )
    renderPage()
    expect(await screen.findByText('Remote MCP settings')).toBeInTheDocument()
    expect(document.body.textContent).not.toMatch(/restart/i)
    expect(localStorage.getItem('mcp_restart_pending_settings')).toBeNull()
  })

  // Web #2734 and the maintainer's decision of 2026-12-15: order placement
  // through Remote MCP starts off, and the page says how to turn it on.
  it('shows order placement through Remote MCP off and saves it when turned on', async () => {
    api.updateMCPSettings.mockResolvedValue({
      status: 'success',
      restart_required: false,
      settings_pending: {
        http_enabled: false,
        public_url: '',
        mcp_url: '',
        require_approval: true,
        write_scope_enabled: true,
        remote_write_enabled: true,
      },
    })
    renderPage()
    const remote = await screen.findByRole('switch', {
      name: 'Allow order placement through Remote MCP',
    })
    expect(remote).toHaveAttribute('aria-checked', 'false')
    expect(
      screen.getByText(/Order placement through Remote MCP starts off; turn it on below/)
    ).toBeInTheDocument()
    expect(
      screen.getByText(/can read quotes, holdings, positions and funds only/)
    ).toBeInTheDocument()
    fireEvent.click(remote)
    fireEvent.click(screen.getByRole('button', { name: /save changes/i }))
    await waitFor(() =>
      expect(api.updateMCPSettings).toHaveBeenCalledWith(
        expect.objectContaining({ remote_write_enabled: true, write_scope_enabled: true })
      )
    )
  })

  // docs-9: no OAuth sign-in, refresh tokens, JWT claims or log file on the
  // desktop; the kill switch revokes access tokens and turns order tools off.
  it('describes the kill switch, the address and the audit as the desktop has them', async () => {
    renderPage()
    expect(await screen.findByText(/MCP audit in OpenAlgo's logs database/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /kill switch/i }))
    const dialog = (await screen.findByText('Trigger the Remote MCP kill switch?')).closest(
      '[role="alertdialog"], [role="dialog"]'
    ) as HTMLElement
    expect(dialog).toHaveTextContent('revokes every MCP access token at once')
    expect(dialog).toHaveTextContent('turns off order placement for AI clients')
    // The kill switch clears both order switches; the dialog names both.
    expect(dialog).toHaveTextContent('Allow order placement above')
    expect(dialog).toHaveTextContent('Allow order placement through Remote MCP')
    const text = document.body.textContent ?? ''
    for (const untrue of ['mcp.jsonl', '/oauth/', 'JWT', 'refresh token', 'OAuth dance']) {
      expect(text, untrue).not.toContain(untrue)
    }
  })
})
