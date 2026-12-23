import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import Analyzer from './Analyzer'
import Sandbox from './Sandbox'

const isBefore = (first: Element, second: Element) =>
  Boolean(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING)

// The Analyzer (Sandbox Request Monitor) and Sandbox Configuration pages
// state the sandbox's limits where traders review sandbox results.
describe('Sandbox model note on the sandbox pages', () => {
  beforeEach(() => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify({ status: 'error' }), { status: 200 }))
    )
  })
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('is on the Analyzer page', async () => {
    render(
      <MemoryRouter>
        <Analyzer />
      </MemoryRouter>
    )
    const note = await screen.findByText('Sandbox model')
    expect(screen.getByText(/in full or not at all/)).toBeInTheDocument()
    // Below the page's own figures, so the page starts where the web's does.
    expect(isBefore(screen.getByText('Total Requests'), note)).toBe(true)
  })

  it('is on the Sandbox page', async () => {
    render(
      <MemoryRouter>
        <Sandbox />
      </MemoryRouter>
    )
    const note = await screen.findByText('Sandbox model')
    expect(screen.getByText(/P&L is shown before charges/)).toBeInTheDocument()
    expect(isBefore(screen.getByText('Configure sandbox environment settings'), note)).toBe(true)
  })
})
