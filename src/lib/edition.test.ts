import { afterEach, describe, expect, it, vi } from 'vitest'
import { loadEdition, resetEditionForTests } from './edition'

function reply(body: unknown, ok = true) {
  return Promise.resolve(new Response(JSON.stringify(body), { status: ok ? 200 : 500 }))
}

afterEach(() => {
  vi.unstubAllGlobals()
  resetEditionForTests()
})

describe('loadEdition', () => {
  it('reads the OpenAlgo server from app-info, once', async () => {
    const fetch = vi.fn(() => reply({ status: 'success', product: 'desktop', edition: 'server' }))
    vi.stubGlobal('fetch', fetch)
    expect(await loadEdition()).toBe('server')
    expect(await loadEdition()).toBe('server')
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(fetch).toHaveBeenCalledWith('/auth/app-info')
  })

  it('is the desktop for an older answer without an edition', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(() => reply({ status: 'success', product: 'desktop' }))
    )
    expect(await loadEdition()).toBe('desktop')
  })

  it('is the desktop when the ask fails, and asks again next time', async () => {
    const fetch = vi.fn(() => Promise.reject(new Error('offline')))
    vi.stubGlobal('fetch', fetch)
    expect(await loadEdition()).toBe('desktop')
    await loadEdition()
    expect(fetch).toHaveBeenCalledTimes(2)
  })

  it('never reads a failed reply as the server', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(() => reply({ status: 'success', edition: 'server' }, false))
    )
    expect(await loadEdition()).toBe('desktop')
  })
})
