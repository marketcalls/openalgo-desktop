import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { SymbolsPanel } from '@/components/developer/SymbolsPanel'
import { render, screen } from '@/test/test-utils'
import { pressable } from './pressable'

describe('a row that is picked', () => {
  it('answers a click, Enter and Space alike', async () => {
    const onPress = vi.fn()
    render(<div {...pressable(onPress)}>SBIN</div>)
    await userEvent.tab()
    expect(screen.getByRole('button', { name: 'SBIN' })).toHaveFocus()
    await userEvent.click(screen.getByRole('button', { name: 'SBIN' }))
    await userEvent.keyboard('{Enter}')
    await userEvent.keyboard(' ')
    await userEvent.keyboard('a')
    expect(onPress).toHaveBeenCalledTimes(3)
  })
})

describe('the symbols of a stream console', () => {
  const symbol = { symbol: 'SBIN', name: 'State Bank of India', exchange: 'NSE' }
  const panel = {
    searchRef: { current: null },
    searchQuery: 'SBI',
    onSearchQueryChange: vi.fn(),
    onSearchFocus: vi.fn(),
    isSearching: false,
    showResults: true,
    results: [symbol],
    searchExchange: '_all',
    onSearchExchangeChange: vi.fn(),
    exchanges: [],
    symbols: [['NSE:INFY', { symbol: 'INFY', exchange: 'NSE', subscriptions: new Set() }]],
    isConnected: true,
    depthLevel: 5,
    onSubscribeAll: vi.fn(),
    onUnsubscribeAll: vi.fn(),
    onClearAll: vi.fn(),
  } as unknown as Omit<Parameters<typeof SymbolsPanel>[0], 'onPick' | 'onRemove'>

  it('adds a result and removes a symbol from the keyboard, each by its name', async () => {
    const onPick = vi.fn()
    const onRemove = vi.fn()
    render(<SymbolsPanel {...panel} onPick={onPick} onRemove={onRemove} />)
    screen.getByRole('button', { name: /SBIN.*State Bank of India/ }).focus()
    await userEvent.keyboard('{Enter}')
    expect(onPick).toHaveBeenCalledWith('SBIN', 'NSE')
    screen.getByRole('button', { name: 'Remove NSE:INFY' }).focus()
    await userEvent.keyboard('{Enter}')
    expect(onRemove).toHaveBeenCalledWith('INFY', 'NSE')
  })
})
