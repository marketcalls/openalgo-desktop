import { afterEach, describe, expect, it, vi } from 'vitest'
import { render, screen } from '@/test/test-utils'
import { ScrollBox } from './scroll-box'

type Side = 'scrollWidth' | 'clientWidth' | 'scrollHeight' | 'clientHeight'

/** jsdom lays nothing out, so the test gives the box its size. */
function size(sides: Partial<Record<Side, number>>) {
  for (const [side, value] of Object.entries(sides)) {
    vi.spyOn(HTMLElement.prototype, side as Side, 'get').mockReturnValue(value)
  }
}

function renderBox(style?: React.CSSProperties) {
  render(
    <ScrollBox data-testid="box" style={style}>
      <p>Spot 26,012.45</p>
    </ScrollBox>
  )
  return screen.getByTestId('box')
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('ScrollBox', () => {
  it('is a keyboard stop while its rows are taller than it', () => {
    size({ scrollHeight: 900, clientHeight: 500 })
    expect(renderBox()).toHaveAttribute('tabindex', '0')
  })

  it('is a keyboard stop while its content is wider than it', () => {
    size({ scrollWidth: 700, clientWidth: 390 })
    expect(renderBox()).toHaveAttribute('tabindex', '0')
  })

  it('adds no stop when everything fits', () => {
    size({ scrollWidth: 390, clientWidth: 390, scrollHeight: 500, clientHeight: 500 })
    expect(renderBox()).not.toHaveAttribute('tabindex')
  })

  // The figure strip clips its outer hairline from the tablet up, which makes
  // its content one pixel wider than the strip with nothing to scroll to.
  it('adds no stop for an edge it only clips', () => {
    size({ scrollWidth: 1441, clientWidth: 1440 })
    expect(renderBox({ overflowX: 'hidden', overflowY: 'hidden' })).not.toHaveAttribute('tabindex')
  })
})
