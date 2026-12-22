import { act, renderHook, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { EDITION_RETRY_MS, resetEditionForTests, useEdition } from './edition'

function reply(body: unknown, ok = true) {
  return Promise.resolve(new Response(JSON.stringify(body), { status: ok ? 200 : 500 }))
}

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  resetEditionForTests()
})

describe('useEdition', () => {
  it('reads the OpenAlgo server from app-info, once for every page that asks', async () => {
    const fetch = vi.fn(() => reply({ status: 'success', product: 'desktop', edition: 'server' }))
    vi.stubGlobal('fetch', fetch)
    const first = renderHook(() => useEdition())
    expect(first.result.current).toBeNull()
    await waitFor(() => expect(first.result.current).toBe('server'))
    expect(renderHook(() => useEdition()).result.current).toBe('server')
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(fetch).toHaveBeenCalledWith('/auth/app-info')
  })

  it('is the desktop for an older answer without an edition', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(() => reply({ status: 'success', product: 'desktop' }))
    )
    const { result } = renderHook(() => useEdition())
    await waitFor(() => expect(result.current).toBe('desktop'))
  })

  it('stays unknown while the ask fails, and learns the server on a later one', async () => {
    vi.useFakeTimers()
    const fetch = vi
      .fn()
      .mockImplementationOnce(() => Promise.reject(new Error('offline')))
      .mockImplementationOnce(() => reply({ status: 'success', edition: 'server' }, false))
      .mockImplementation(() => reply({ status: 'success', edition: 'server' }))
    vi.stubGlobal('fetch', fetch)
    const { result } = renderHook(() => useEdition())
    await act(() => vi.advanceTimersByTimeAsync(0))
    expect(result.current).toBeNull()
    await act(() => vi.advanceTimersByTimeAsync(EDITION_RETRY_MS))
    expect(fetch).toHaveBeenCalledTimes(2)
    expect(result.current).toBeNull()
    await act(() => vi.advanceTimersByTimeAsync(EDITION_RETRY_MS))
    expect(result.current).toBe('server')
    await act(() => vi.advanceTimersByTimeAsync(EDITION_RETRY_MS * 3))
    expect(fetch).toHaveBeenCalledTimes(3)
  })

  it('stops asking once no page waits for the answer', async () => {
    vi.useFakeTimers()
    const fetch = vi.fn(() => Promise.reject(new Error('offline')))
    vi.stubGlobal('fetch', fetch)
    const { unmount } = renderHook(() => useEdition())
    await act(() => vi.advanceTimersByTimeAsync(0))
    unmount()
    await act(() => vi.advanceTimersByTimeAsync(EDITION_RETRY_MS * 3))
    expect(fetch).toHaveBeenCalledTimes(1)
  })
})
