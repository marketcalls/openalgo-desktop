import { afterEach, describe, expect, it, vi } from 'vitest'
import { render, screen } from '@/test/test-utils'
import { Table, TableBody, TableCell, TableRow } from './table'

/** jsdom lays nothing out, so the test gives the box its widths. */
function widths(scrollWidth: number, clientWidth: number) {
  vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockReturnValue(scrollWidth)
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(clientWidth)
}

function renderTable() {
  render(
    <Table>
      <TableBody>
        <TableRow>
          <TableCell>SBIN</TableCell>
        </TableRow>
      </TableBody>
    </Table>
  )
  return screen.getByRole('table').parentElement as HTMLElement
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('Table', () => {
  it('is a keyboard stop while it is wider than its panel', () => {
    widths(900, 600)
    expect(renderTable()).toHaveAttribute('tabindex', '0')
  })

  it('adds no stop when it fits', () => {
    widths(600, 600)
    expect(renderTable()).not.toHaveAttribute('tabindex')
  })
})
