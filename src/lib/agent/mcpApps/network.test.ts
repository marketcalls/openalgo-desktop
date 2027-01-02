/** A view's hosts are OpenAlgo's decision, and no link of a view's leads to OpenAlgo. */

import { describe, expect, it } from 'vitest'
import type { ViewPage } from '@/api/agentApps'
import { leadsToOpenAlgo, viewNetwork } from './network'

const APP = 'http://127.0.0.1:5000/agent/7'
const page: ViewPage = {
  server: 'excalidraw',
  uri: 'ui://excalidraw/app.html',
  html: '<p>view</p>',
  connect_domains: ['https://api.example.com'],
  resource_domains: ['https://esm.sh'],
  refused_domains: ['http://127.0.0.1:5000'],
  border: true,
  loopback: false,
}

describe('viewNetwork', () => {
  it('tells what OpenAlgo refused beside what the page gets', () => {
    expect(viewNetwork(page)).toEqual({
      connect: ['https://api.example.com'],
      resources: ['https://esm.sh'],
      refused: ['http://127.0.0.1:5000'],
    })
  })

  it('still drops a host that should never have been sent', () => {
    const own = window.location.origin
    const network = viewNetwork({ ...page, connect_domains: [own], loopback: true })
    expect(network.connect).toEqual([])
    expect(network.refused).toContain(own)
  })
})

describe('leadsToOpenAlgo', () => {
  const leads = (url: string, loopback = false, own = APP) =>
    leadsToOpenAlgo(new URL(url).href, loopback, own)

  it('lets a link out to the internet go', () => {
    expect(leads('https://excalidraw.com/')).toBe(false)
    expect(leads('https://127.example.com/')).toBe(false)
  })

  it.each([
    'http://127.0.0.1:5000/auth/logout',
    'http://localhost:5000/auth/logout',
    'http://localhost.:5000/',
    'http://app.localhost:5000/',
    'http://127.1:5000/',
    'http://2130706433:5000/',
    'http://0.0.0.0:5000/',
    'http://[::1]:5000/',
    'http://[::ffff:127.0.0.1]:5000/',
    'http://127.0.0.1:8123/',
  ])('refuses %s for a connector that is elsewhere', (url) => {
    expect(leads(url)).toBe(true)
  })

  it('lets a connector on this computer name its own port, never the one of OpenAlgo', () => {
    expect(leads('http://127.0.0.1:8123/', true)).toBe(false)
    expect(leads('http://localhost:5000/', true)).toBe(true)
  })

  it('refuses the address the trader has OpenAlgo open at, on any port', () => {
    const phone = 'http://192.168.1.20:5000/agent'
    expect(leads('http://192.168.1.20:5000/auth/logout', false, phone)).toBe(true)
    expect(leads('http://192.168.1.20/', false, phone)).toBe(true)
    const named = 'https://trade.example.com/'
    for (const link of ['https://trade.example.com./', 'http://TRADE.Example.com:8443/']) {
      expect(leads(link, false, named)).toBe(true)
    }
    const v6 = 'http://[fd12::1]:5000/'
    expect(leads('http://[FD12:0:0::1]/', false, v6)).toBe(true)
  })

  it('leaves the names it cannot know to OpenAlgo, which is asked about every link', () => {
    for (const link of ['https://algo.example.com/', 'http://192.168.1.1/', 'http://router/']) {
      expect(leads(link)).toBe(false)
    }
  })
})
