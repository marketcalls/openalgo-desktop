import { afterEach, describe, expect, it, vi } from 'vitest'
import { resetEditionForTests } from '@/lib/edition'
import { render, screen } from '@/test/test-utils'

vi.mock('@/api/client', () => ({ fetchCSRFToken: vi.fn(async () => 'token') }))

import Setup from './Setup'

function appInfo(edition: string) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response(JSON.stringify({ status: 'success', edition })))
  )
}

afterEach(() => {
  vi.unstubAllGlobals()
  resetEditionForTests()
})

describe('Setup on the OpenAlgo server', () => {
  it('sends the trader to the command line instead of showing the form', async () => {
    appInfo('server')
    render(<Setup />)
    expect(await screen.findByText('Create the account on the server')).toBeInTheDocument()
    expect(screen.getByText(/openalgo-server setup/)).toBeInTheDocument()
    expect(screen.queryByLabelText('Username')).toBeNull()
  })

  it('keeps the form on the desktop', async () => {
    appInfo('desktop')
    render(<Setup />)
    expect(await screen.findByLabelText('Username')).toBeInTheDocument()
    expect(screen.queryByText('Create the account on the server')).toBeNull()
  })
})
