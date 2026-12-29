/**
 * UI-02: a stop shows only once the server has saved it, and a failed save or
 * removal says so. The web showed the stop before the save and dropped the
 * error (`.catch(() => {})`), so a trader could watch a stop that nothing
 * enforced, or see one removed that the server still held.
 */
import { act, renderHook, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { type AppMode, useThemeStore } from '@/stores/themeStore'
import {
  type SLState,
  STOPS_NOT_KNOWN_READ_AGAIN_MS,
  STOPS_READ_AGAIN_MS,
  useTrailingSL,
} from './useTrailingSL'

const api = vi.hoisted(() => ({
  getSLStates: vi.fn(),
  saveSL: vi.fn(),
  deleteSL: vi.fn(),
}))
const toast = vi.hoisted(() => ({ error: vi.fn(), success: vi.fn() }))

vi.mock('@/api/scalping', () => ({ scalpingApi: api }))
vi.mock('@/utils/toast', () => ({ showToast: toast }))
// The books' own refresh, as an order event triggers it.
const events = vi.hoisted(() => ({ refresh: () => {} }))
vi.mock('./useOrderEventRefresh', () => ({
  useOrderEventRefresh: (refresh: () => void) => {
    events.refresh = refresh
  },
}))

const stop: SLState = {
  symbol: 'NIFTY28OCT2625000CE',
  exchange: 'NFO',
  product: 'NRML',
  side: 'BUY',
  entry: 100,
  quantity: 75,
  initialSl: 90,
  trailingEnabled: false,
  trailingStep: 0,
  highestPrice: 100,
  lowestPrice: 100,
  currentSl: 90,
  target: 0,
  active: true,
}
const key = 'NFO:NIFTY28OCT2625000CE:NRML'
const savedRow = {
  symbol: stop.symbol,
  exchange: 'NFO',
  product: 'NRML',
  side: 'BUY',
  entry_price: 100,
  quantity: 75,
  initial_sl: 90,
  trailing_enabled: false,
  trailing_step: 0,
  highest_price: 100,
  lowest_price: 100,
  current_sl: 90,
  target: 0,
  is_active: true,
}

async function mounted(initial: unknown[] = []) {
  api.getSLStates.mockResolvedValue({ status: 'success', data: initial })
  const hook = renderHook(() => useTrailingSL('live'))
  await waitFor(() => expect(api.getSLStates).toHaveBeenCalled())
  return hook
}

describe('useTrailingSL shows a stop only once the server acknowledged it', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('a save the request never completed shows no stop and says to treat the position as unprotected', async () => {
    const { result } = await mounted()
    api.saveSL.mockRejectedValue(new Error('network'))
    let saved: boolean | undefined
    await act(async () => {
      saved = await result.current.setSL(stop)
    })
    expect(saved).toBe(false)
    expect(result.current.slMap[key]).toBeUndefined()
    expect(toast.error).toHaveBeenCalledWith(
      'OpenAlgo did not confirm the stop-loss or the target. Unless its row shows a stop-loss, treat this position as not protected, and try again.',
      undefined,
      { duration: Number.POSITIVE_INFINITY }
    )
  })

  it('a save the server refused shows no stop and says so', async () => {
    const { result } = await mounted()
    api.saveSL.mockResolvedValue({ status: 'error', message: 'Failed to save SL state' })
    let saved: boolean | undefined
    await act(async () => {
      saved = await result.current.setSL(stop)
    })
    expect(saved).toBe(false)
    expect(result.current.slMap[key]).toBeUndefined()
    expect(toast.error).toHaveBeenCalledTimes(1)
  })

  it('a saved stop shows as the server recorded it', async () => {
    const { result } = await mounted()
    api.saveSL.mockResolvedValue({ status: 'success', data: { ...savedRow, current_sl: 91 } })
    let saved: boolean | undefined
    await act(async () => {
      saved = await result.current.setSL(stop)
    })
    expect(saved).toBe(true)
    expect(result.current.slMap[key]?.currentSl).toBe(91)
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('a removal that failed keeps the stop on screen and says to treat it as active', async () => {
    const { result } = await mounted([savedRow])
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
    api.deleteSL.mockRejectedValue(new Error('network'))
    let cleared: boolean | undefined
    await act(async () => {
      cleared = await result.current.clearSL(stop.symbol, 'NFO', 'NRML')
    })
    expect(cleared).toBe(false)
    expect(result.current.slMap[key]).toBeDefined()
    expect(toast.error).toHaveBeenCalledWith(
      'OpenAlgo did not confirm the removal. Treat the stop-loss or the target as active as long as the row shows it, and try again.',
      undefined,
      { duration: Number.POSITIVE_INFINITY }
    )
  })

  it('an acknowledged removal reads the stops back, so one the server kept shows again', async () => {
    const { result } = await mounted([savedRow])
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
    api.deleteSL.mockResolvedValue({ status: 'success', deleted: false })
    const reads = api.getSLStates.mock.calls.length
    await act(async () => {
      await result.current.clearSL(stop.symbol, 'NFO', 'NRML')
    })
    expect(api.getSLStates.mock.calls.length).toBe(reads + 1)
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
  })

  it('a list that could not be read keeps the stops shown and marks them out of date (NEW-TR-07)', async () => {
    api.getSLStates.mockResolvedValue({ status: 'success', data: [savedRow] })
    const { result } = renderHook(() => useTrailingSL('live'))
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
    expect(result.current.slUnavailable).toBe(false)

    api.getSLStates.mockRejectedValue(new Error('Request failed with status code 500'))
    act(() => events.refresh())
    await waitFor(() => expect(result.current.slUnavailable).toBe(true))
    expect(result.current.slMap[key]).toBeDefined()

    api.getSLStates.mockResolvedValue({ status: 'error', message: 'unavailable' })
    act(() => events.refresh())
    await waitFor(() => expect(api.getSLStates).toHaveBeenCalledTimes(3))
    expect(result.current.slUnavailable).toBe(true)
    expect(result.current.slMap[key]).toBeDefined()

    api.getSLStates.mockResolvedValue({ status: 'success', data: [savedRow] })
    act(() => events.refresh())
    await waitFor(() => expect(result.current.slUnavailable).toBe(false))
  })

  it("never shows one mode's stops in the other, not even when the read after the switch fails", async () => {
    api.getSLStates.mockResolvedValue({ status: 'success', data: [savedRow], mode: 'analyze' })
    const { result, rerender } = renderHook(({ mode }) => useTrailingSL(mode), {
      initialProps: { mode: 'analyzer' as AppMode },
    })
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())

    api.getSLStates.mockRejectedValue(new Error('Request failed with status code 500'))
    rerender({ mode: 'live' })
    expect(result.current.slMap).toEqual({})
    await waitFor(() => expect(result.current.slUnavailable).toBe(true))
    expect(result.current.slMap).toEqual({})
  })

  it('never takes the list of the other mode, not even an empty one', async () => {
    const { result } = await mounted([savedRow])
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
    // Another program switched OpenAlgo, and the page does not know yet.
    const sandboxStop = { ...savedRow, symbol: 'NIFTY28OCT2625000PE' }
    for (const data of [[sandboxStop], []]) {
      api.getSLStates.mockResolvedValue({ status: 'success', data, mode: 'analyze' })
      await act(async () => events.refresh())
      expect(Object.keys(result.current.slMap)).toEqual([key])
      expect(result.current.slUnavailable).toBe(true)
    }
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('drops a list that was on its way when the mode changed', async () => {
    let late: (value: unknown) => void = () => {}
    api.getSLStates.mockReturnValueOnce(
      new Promise((resolve) => {
        late = resolve
      })
    )
    const { result, rerender } = renderHook(({ mode }) => useTrailingSL(mode), {
      initialProps: { mode: 'analyzer' as AppMode },
    })
    api.getSLStates.mockResolvedValue({ status: 'success', data: [] })
    rerender({ mode: 'live' })
    await waitFor(() => expect(api.getSLStates).toHaveBeenCalledTimes(2))
    await act(async () => late({ status: 'success', data: [savedRow], mode: 'analyze' }))
    expect(result.current.slMap).toEqual({})
  })

  it.each(['a save', 'a removal'])(
    'keeps to the mode shown by the time %s is answered',
    async (request) => {
      api.getSLStates.mockResolvedValue({ status: 'success', data: [savedRow], mode: 'live' })
      const { result, rerender } = renderHook(({ mode }) => useTrailingSL(mode), {
        initialProps: { mode: 'live' as AppMode },
      })
      await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
      let answer: (value: unknown) => void = () => {}
      const pending = new Promise((resolve) => {
        answer = resolve
      })
      api.saveSL.mockReturnValue(pending)
      api.deleteSL.mockReturnValue(pending)
      const { setSL, clearSL } = result.current
      const asked = request === 'a save' ? setSL(stop) : clearSL(stop.symbol, 'NFO', 'NRML')

      const sandboxKey = 'NFO:NIFTY28OCT2625000PE:NRML'
      const sandboxStop = { ...savedRow, symbol: 'NIFTY28OCT2625000PE' }
      api.getSLStates.mockResolvedValue({ status: 'success', data: [sandboxStop], mode: 'analyze' })
      rerender({ mode: 'analyzer' })
      await waitFor(() => expect(result.current.slMap[sandboxKey]).toBeDefined())
      await act(async () => {
        answer({ status: 'success', data: savedRow })
        await asked
      })
      expect(Object.keys(result.current.slMap)).toEqual([sandboxKey])
      expect(result.current.slUnavailable).toBe(false)
    }
  )
})

describe('useTrailingSL and the mode the stops are for', () => {
  const STAY = { duration: Number.POSITIVE_INFINITY }
  const refusal = {
    response: {
      status: 409,
      data: { status: 'error', message: 'OpenAlgo is in Analyzer mode now.', mode: 'analyze' },
    },
  }

  beforeEach(() => {
    vi.clearAllMocks()
    useThemeStore.setState({ appMode: 'live' })
  })

  afterEach(() => {
    useThemeStore.setState({ appMode: 'live' })
  })

  it('names the mode shown when it saves and removes a stop', async () => {
    api.getSLStates.mockResolvedValue({ status: 'success', data: [], mode: 'analyze' })
    const { result } = renderHook(() => useTrailingSL('analyzer'))
    api.saveSL.mockResolvedValue({ status: 'success', data: savedRow })
    api.deleteSL.mockResolvedValue({ status: 'success', deleted: true })
    await act(async () => {
      await result.current.setSL(stop)
      await result.current.clearSL(stop.symbol, 'NFO', 'NRML')
    })
    expect(api.saveSL.mock.calls[0][0]).toMatchObject({ mode: 'analyze' })
    expect(api.deleteSL).toHaveBeenCalledWith(stop.symbol, 'NFO', 'NRML', 'analyze')
  })

  it("shows the server's reason and follows it when OpenAlgo is in the other mode", async () => {
    const { result } = await mounted()
    api.saveSL.mockRejectedValue(refusal)
    let saved: boolean | undefined
    await act(async () => {
      saved = await result.current.setSL(stop)
    })
    expect(saved).toBe(false)
    expect(result.current.slMap[key]).toBeUndefined()
    expect(toast.error).toHaveBeenCalledWith('OpenAlgo is in Analyzer mode now.', undefined, STAY)
    expect(useThemeStore.getState().appMode).toBe('analyzer')
  })

  it('shows why the server refuses the stop itself, and keeps the one it has', async () => {
    api.getSLStates.mockResolvedValue({ status: 'success', data: [savedRow] })
    const { result } = renderHook(() => useTrailingSL('live'))
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
    const message = 'The stop-loss was not saved: the position is now 65 short.'
    api.saveSL.mockRejectedValue({ response: { status: 409, data: { message } } })
    await act(async () => {
      expect(await result.current.setSL({ ...stop, initialSl: 1 })).toBe(false)
    })
    expect(toast.error).toHaveBeenCalledWith(message, undefined, STAY)
    expect(result.current.slMap[key]?.initialSl).toBe(savedRow.initial_sl)
  })

  it('adds what the page did about the refusal to its reason', async () => {
    const follow = vi.fn(() => ' One-Click is off now.')
    api.getSLStates.mockResolvedValue({ status: 'success', data: [savedRow] })
    const { result } = renderHook(() => useTrailingSL('live', follow))
    await waitFor(() => expect(result.current.slMap[key]).toBeDefined())
    api.saveSL.mockRejectedValue(refusal)
    api.deleteSL.mockRejectedValue(refusal)
    await act(async () => {
      await result.current.setSL(stop)
      await result.current.clearSL(stop.symbol, 'NFO', 'NRML')
    })
    expect(follow.mock.calls).toEqual([['analyze'], ['analyze']])
    expect(toast.error.mock.calls.map(([message]) => message)).toEqual(
      Array(2).fill('OpenAlgo is in Analyzer mode now. One-Click is off now.')
    )
    expect(result.current.slMap[key]).toBeDefined()
  })

  it('leaves out of the request what it is told to leave to the server', async () => {
    const { result } = await mounted()
    api.saveSL.mockResolvedValue({ status: 'success', data: savedRow })
    const { currentSl, highestPrice, lowestPrice, ...settings } = stop
    await act(async () => {
      await result.current.setSL(settings)
    })
    const sent = JSON.parse(JSON.stringify(api.saveSL.mock.calls[0][0]))
    expect(sent).toMatchObject({ initial_sl: 90 })
    for (const level of ['current_sl', 'highest_price', 'lowest_price']) {
      expect(sent).not.toHaveProperty(level)
    }
  })
})

describe('useTrailingSL and whether a stop is watched', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.useFakeTimers()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('reads the list again while it has stops, as no event tells of a lost price', async () => {
    api.getSLStates.mockResolvedValue({ status: 'success', data: [{ ...savedRow, watched: true }] })
    const { result } = renderHook(() => useTrailingSL('live'))
    await act(() => vi.advanceTimersByTimeAsync(0))
    expect(result.current.slMap[key]?.watched).toBe(true)

    api.getSLStates.mockResolvedValue({
      status: 'success',
      data: [{ ...savedRow, watched: false }],
    })
    await act(() => vi.advanceTimersByTimeAsync(STOPS_READ_AGAIN_MS))
    expect(result.current.slMap[key]?.watched).toBe(false)

    api.getSLStates.mockResolvedValue({ status: 'success', data: [] })
    await act(() => vi.advanceTimersByTimeAsync(STOPS_READ_AGAIN_MS))
    const reads = api.getSLStates.mock.calls.length
    await act(() => vi.advanceTimersByTimeAsync(5 * STOPS_READ_AGAIN_MS))
    expect(api.getSLStates).toHaveBeenCalledTimes(reads)
  })

  it('never takes a stop for watched that the server says nothing of', async () => {
    for (const said of [{}, { watched: null }]) {
      api.getSLStates.mockResolvedValue({ status: 'success', data: [{ ...savedRow, ...said }] })
      const { result, unmount } = renderHook(() => useTrailingSL('live'))
      await act(() => vi.advanceTimersByTimeAsync(0))
      expect(result.current.slMap[key]).toBeDefined()
      expect(result.current.slMap[key]?.watched).toBeUndefined()
      unmount()
    }
  })

  it('asks again soon for a stop just saved, until the server knows', async () => {
    api.getSLStates.mockResolvedValue({ status: 'success', data: [] })
    const { result } = renderHook(() => useTrailingSL('live'))
    await act(() => vi.advanceTimersByTimeAsync(0))
    api.saveSL.mockResolvedValue({ status: 'success', data: { ...savedRow, watched: null } })
    await act(async () => {
      await result.current.setSL(stop)
    })
    expect(result.current.slMap[key]?.watched).toBeUndefined()
    api.getSLStates.mockResolvedValue({ status: 'success', data: [{ ...savedRow, watched: true }] })
    await act(() => vi.advanceTimersByTimeAsync(STOPS_NOT_KNOWN_READ_AGAIN_MS))
    expect(result.current.slMap[key]?.watched).toBe(true)
    const reads = api.getSLStates.mock.calls.length
    await act(() => vi.advanceTimersByTimeAsync(STOPS_READ_AGAIN_MS - 1))
    expect(api.getSLStates).toHaveBeenCalledTimes(reads)
  })
})
