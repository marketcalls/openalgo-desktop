import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { PnlLeftOutNote } from './PnlLeftOutNote'

const sbin = { symbol: 'SBIN', exchange: 'NSE' }

describe('PnlLeftOutNote', () => {
  it('says nothing when everything was read, or before the first read', () => {
    const { container, rerender } = render(<PnlLeftOutNote leftOut={null} />)
    expect(container).toBeEmptyDOMElement()
    rerender(<PnlLeftOutNote leftOut={{ positionsRead: true, symbols: [] }} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('says that carried positions are missing when the position book failed', () => {
    render(<PnlLeftOutNote leftOut={{ positionsRead: false, symbols: [] }} />)
    const note = screen.getByRole('status')
    expect(note).toHaveTextContent('These figures are not complete.')
    expect(note).toHaveTextContent('Positions carried from earlier days are left out')
    expect(note).not.toHaveTextContent('No price history')
  })

  it('names the contracts without candles, and counts the rest of a long list', () => {
    const { rerender } = render(
      <PnlLeftOutNote
        leftOut={{ positionsRead: true, symbols: [sbin, { symbol: 'CRUDEOIL', exchange: 'MCX' }] }}
      />
    )
    const note = screen.getByRole('status')
    expect(note).toHaveTextContent(
      'No price history for SBIN (NSE), CRUDEOIL (MCX): their P&L is left out.'
    )
    expect(note).not.toHaveTextContent('Your positions could not be read')

    const many = Array.from({ length: 9 }, (_, i) => ({ symbol: `S${i}`, exchange: 'NSE' }))
    rerender(<PnlLeftOutNote leftOut={{ positionsRead: true, symbols: many }} />)
    expect(screen.getByRole('status')).toHaveTextContent('S5 (NSE) and 3 more')
  })
})
