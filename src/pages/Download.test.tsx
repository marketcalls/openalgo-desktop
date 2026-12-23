import { axe, toHaveNoViolations } from 'jest-axe'
import { describe, expect, it } from 'vitest'
import { DESKTOP_LATEST_RELEASE_URL } from '@/components/desktop/DownloadThisApp'
import { render, screen, within } from '@/test/test-utils'
import Download from './Download'

expect.extend(toHaveNoViolations)

function cardOf(name: string): HTMLElement {
  const heading = screen.getByRole('heading', { level: 2, name })
  const card = heading.closest<HTMLElement>('[data-slot="card"]')
  if (!card) throw new Error(`no card for ${name}`)
  return card
}

describe('Download page', () => {
  // Web b592e914f: the companion apps, each with its explainer and download.
  it('offers FastScalper, the Chrome Plugin and the Excel Add-in', () => {
    render(<Download />)
    const downloads = screen.getByRole('navigation', { name: 'Downloads' })
    expect(
      within(downloads)
        .getAllByRole('link')
        .map((link) => link.textContent)
    ).toEqual(['FastScalper Desktop', 'Chrome Plugin', 'Excel Add-in'])

    expect(
      within(cardOf('Chrome Plugin')).getByRole('link', { name: /Download ZIP/ })
    ).toHaveAttribute(
      'href',
      'https://github.com/marketcalls/openalgo-chrome/releases/download/v2.0.1/openalgo-chrome-v2.0.1.zip'
    )
    expect(
      within(cardOf('Excel Add-in')).getByRole('link', { name: /Download EXE/ })
    ).toHaveAttribute(
      'href',
      'https://github.com/marketcalls/OpenAlgo-Excel/releases/download/v1.0.7/OpenAlgoSetup.exe'
    )
    expect(within(cardOf('FastScalper Desktop')).getAllByRole('link').length).toBeGreaterThan(1)
  })

  // Desktop: the web's OpenAlgo Desktop card offers installers of the version
  // written into the page. Inside the app it would offer the app the trader
  // is running, out of date after the next update.
  it('offers no OpenAlgo Desktop installer and says updates come in the app', () => {
    render(<Download />)
    const hrefs = screen.getAllByRole('link').map((link) => link.getAttribute('href') ?? '')
    expect(hrefs.filter((href) => href.includes('openalgo-desktop/releases/download'))).toEqual([])

    const thisApp = cardOf('OpenAlgo Desktop')
    expect(thisApp).toHaveTextContent('This is the app you are using.')
    expect(thisApp).toHaveTextContent('New versions come as an in-app update')
    expect(within(thisApp).getByRole('link', { name: /Release page/ })).toHaveAttribute(
      'href',
      DESKTOP_LATEST_RELEASE_URL
    )
    expect(screen.getByText(/On this computer, your OpenAlgo is this app\./)).toBeVisible()
  })

  it('opens with the header Home and FAQ open with, Download marked current', () => {
    render(<Download />)

    const header = screen.getByRole('banner')
    expect(within(header).getByRole('link', { name: 'Home' })).toHaveAttribute('href', '/')
    expect(within(header).getByRole('link', { name: 'FAQ' })).toHaveAttribute('href', '/faq')
    expect(within(header).getByRole('link', { name: 'Download' })).toHaveAttribute(
      'aria-current',
      'page'
    )
  })

  it('keeps every way to use OpenAlgo, with the Play and TV links', () => {
    render(<Download />)

    const ways = screen.getByText('Ways to use OpenAlgo').nextElementSibling
    if (!(ways instanceof HTMLElement)) throw new Error('the ways list is missing')
    expect(
      within(ways)
        .getAllByRole('term')
        .map((term) => term.textContent)
    ).toEqual(['OpenAlgo web', 'OpenAlgo Desktop', 'Android', 'Android TV', 'iOS'])
    expect(within(ways).getByRole('link', { name: 'Google Play' })).toHaveAttribute(
      'href',
      'https://play.google.com/store/apps/details?id=in.openalgo.mobile'
    )
    expect(within(ways).getByRole('link', { name: 'How to install' })).toHaveAttribute(
      'href',
      'https://docs.openalgo.in/trading-platform/tv-app'
    )
    // Desktop: the page the trader reads is the app, not OpenAlgo web.
    expect(ways).toHaveTextContent('The whole platform on your own computer. You are using it now.')
  })

  it('has no accessibility violations', async () => {
    const view = render(<Download />)
    expect(await axe(view.container)).toHaveNoViolations()
  })
})
