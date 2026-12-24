/**
 * Run Now on /flow/editor/:id. In Live mode one press would send a workflow's
 * real orders, so the trader is asked first; in Analyzer it runs at once.
 *
 * The API module and the toasts are mocked as in FlowEditor.test.tsx. The mode
 * comes from the server's own answer, so what is stubbed is that request.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useFlowWorkflowStore } from '@/stores/flowWorkflowStore'
import { useThemeStore } from '@/stores/themeStore'
import { checkA11y } from '@/test/a11y-utils'

const api = vi.hoisted(() => ({
  getWorkflow: vi.fn(),
  updateWorkflow: vi.fn(),
  executeWorkflow: vi.fn(),
  getIndexSymbolsLotSizes: vi.fn(async () => []),
}))
vi.mock('@/api/flow', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/api/flow')>()
  return { ...actual, ...api }
})
vi.mock('@/hooks/useProfileMenuItems', () => ({ useProfileMenuItems: () => [] }))
vi.mock('@/utils/toast', () => ({
  showToast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() },
}))

const { default: FlowEditor } = await import('./FlowEditor')

const WORKFLOW = {
  id: 7,
  name: 'Opening range breakout',
  description: null,
  nodes: [
    { id: 'node_1', type: 'start', position: { x: 0, y: 0 }, data: { scheduleType: 'daily' } },
    {
      id: 'node_2',
      type: 'placeOrder',
      position: { x: 0, y: 160 },
      data: { symbol: 'SBIN', exchange: 'NSE', action: 'BUY', quantity: 1 },
    },
  ],
  edges: [{ id: 'e1', source: 'node_1', target: 'node_2' }],
  is_active: false,
}

/** What the server says the mode is; null when it cannot be read. */
let mode: 'live' | 'analyzer' | null
/** What was sent, in order. */
let sent: string[]

beforeEach(() => {
  mode = 'live'
  sent = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (address: string) => {
      if (address !== '/auth/analyzer-mode') return new Response('{}', { status: 404 })
      sent.push('mode')
      if (mode === null) return new Response('{}', { status: 500 })
      const analyzing = mode === 'analyzer'
      return Response.json({ status: 'success', data: { analyze_mode: analyzing } })
    })
  )
  api.getWorkflow.mockReset().mockResolvedValue(WORKFLOW)
  api.updateWorkflow.mockReset().mockImplementation(async (_id: number, data: object) => {
    sent.push('save')
    return { ...WORKFLOW, ...data }
  })
  api.executeWorkflow.mockReset().mockImplementation(async () => {
    sent.push('run')
    return { status: 'success', message: 'Workflow executed', logs: [] }
  })
  useThemeStore.setState({ appMode: 'live' })
  useFlowWorkflowStore.getState().resetWorkflow()
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  useThemeStore.setState({ appMode: 'live' })
})

async function openEditor() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 }, mutations: { retry: false } },
  })
  render(
    <div style={{ width: 1400, height: 900 }}>
      <MemoryRouter initialEntries={['/flow/editor/7']}>
        <QueryClientProvider client={client}>
          <Routes>
            <Route path="/flow/editor/:id" element={<FlowEditor />} />
            <Route path="/flow/shortcuts" element={<p>shortcuts page</p>} />
          </Routes>
        </QueryClientProvider>
      </MemoryRouter>
    </div>
  )
  await screen.findByDisplayValue('Opening range breakout')
  return userEvent.setup()
}

const pressRunNow = (user: ReturnType<typeof userEvent.setup>) =>
  user.click(screen.getByRole('button', { name: 'Run Now' }))

/** Long enough for a run that should not happen to have been sent. */
const settle = () => act(async () => void (await new Promise((done) => setTimeout(done, 30))))

describe('Run Now in Live mode', () => {
  it('asks first, naming the workflow and the real orders, with Cancel as the default', async () => {
    const user = await openEditor()
    await pressRunNow(user)
    const question = await screen.findByRole('dialog', {
      name: 'Run Opening range breakout in Live mode?',
    })
    expect(question).toHaveTextContent('can place real orders with your broker')
    expect(question).not.toHaveTextContent('unsaved')
    const cancel = within(question).getByRole('button', { name: 'Cancel' })
    await waitFor(() => expect(cancel).toHaveFocus())
    await checkA11y(question)

    await user.keyboard('{Enter}')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    await settle()
    expect(api.executeWorkflow).not.toHaveBeenCalled()
  })

  it('runs once when confirmed, even by a double click', async () => {
    // As on screen, the dialog fades out with its button still there for the
    // second click; jsdom runs no animations, so it would be gone at once.
    const computed = window.getComputedStyle
    vi.spyOn(window, 'getComputedStyle').mockImplementation((element, pseudo) => {
      const state = () => element.getAttribute('data-state')
      return new Proxy(computed.call(window, element, pseudo), {
        get: (style, name) =>
          name === 'animationName' && state() ? `fade-${state()}` : Reflect.get(style, name, style),
      })
    })
    const user = await openEditor()
    await pressRunNow(user)
    await user.dblClick(await screen.findByRole('button', { name: 'Run in Live mode' }))
    await waitFor(() => expect(api.executeWorkflow).toHaveBeenCalledWith(7))
    await settle()
    expect(api.executeWorkflow).toHaveBeenCalledTimes(1)
  })

  it('says it saves an edited canvas first, saves it, and runs', async () => {
    const user = await openEditor()
    await user.type(screen.getByRole('textbox', { name: 'Workflow name' }), ' v2')
    await pressRunNow(user)
    const question = await screen.findByRole('dialog', {
      name: 'Run Opening range breakout v2 in Live mode?',
    })
    expect(question).toHaveTextContent('Your unsaved changes are saved first.')
    expect(api.updateWorkflow).not.toHaveBeenCalled()
    await user.click(within(question).getByRole('button', { name: 'Run in Live mode' }))
    await waitFor(() => expect(api.executeWorkflow).toHaveBeenCalledTimes(1))
    // The mode is read last, so nothing slow stands between the answer and the run.
    expect(sent).toEqual(['mode', 'save', 'mode', 'run'])
  })

  it("leaves the canvas's own keys alone while it asks", async () => {
    const user = await openEditor()
    act(() => useFlowWorkflowStore.getState().selectNode('node_2'))
    await pressRunNow(user)
    await screen.findByRole('dialog')
    await user.keyboard('{Delete}?')
    expect(useFlowWorkflowStore.getState().nodes).toHaveLength(2)
    expect(screen.queryByText('shortcuts page')).not.toBeInTheDocument()
  })
})

describe('Run Now in Analyzer mode', () => {
  it('runs at once', async () => {
    mode = 'analyzer'
    const user = await openEditor()
    await pressRunNow(user)
    await waitFor(() => expect(api.executeWorkflow).toHaveBeenCalledTimes(1))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})

describe('Run Now and a mode that is not what the page shows', () => {
  it('asks when the server is in Live, though the page still shows Analyzer', async () => {
    const user = await openEditor()
    act(() => useThemeStore.setState({ appMode: 'analyzer' }))
    await pressRunNow(user)
    expect(await screen.findByRole('dialog')).toHaveTextContent('real orders')
    expect(api.executeWorkflow).not.toHaveBeenCalled()
    expect(useThemeStore.getState().appMode).toBe('live')
  })

  it('asks again when Live became Analyzer before the answer', async () => {
    const user = await openEditor()
    await pressRunNow(user)
    const run = await screen.findByRole('button', { name: 'Run in Live mode' })
    mode = 'analyzer'
    await user.click(run)
    const again = await screen.findByRole('dialog', {
      name: 'Run Opening range breakout in Analyzer mode?',
    })
    expect(again).toHaveTextContent('nothing has run yet')
    // Each order goes where the mode says when it is sent, so no more than that is promised.
    expect(again).toHaveTextContent(
      'its orders go to the sandbox for as long as OpenAlgo stays in Analyzer mode.'
    )
    expect(api.executeWorkflow).not.toHaveBeenCalled()
    await user.click(within(again).getByRole('button', { name: 'Run in Analyzer mode' }))
    await waitFor(() => expect(api.executeWorkflow).toHaveBeenCalledTimes(1))
  })

  it('asks when Analyzer became Live while the canvas was being saved', async () => {
    mode = 'analyzer'
    api.updateWorkflow.mockImplementation(async (_id: number, data: object) => {
      mode = 'live'
      return { ...WORKFLOW, ...data }
    })
    const user = await openEditor()
    await user.type(screen.getByRole('textbox', { name: 'Workflow name' }), ' v2')
    await pressRunNow(user)
    const question = await screen.findByRole('dialog', {
      name: 'Run Opening range breakout v2 in Live mode?',
    })
    expect(question).toHaveTextContent('nothing has run yet')
    expect(api.executeWorkflow).not.toHaveBeenCalled()
  })

  it('asks when the mode cannot be read', async () => {
    mode = null
    const user = await openEditor()
    await pressRunNow(user)
    const question = await screen.findByRole('dialog', { name: 'Run Opening range breakout?' })
    expect(question).toHaveTextContent('could not check')
    expect(question).toHaveTextContent('can place real orders with your broker')
    expect(question).not.toHaveTextContent('has run yet')
    expect(api.executeWorkflow).not.toHaveBeenCalled()
  })

  it('says that nothing has run when the mode cannot be read after the answer', async () => {
    const user = await openEditor()
    await pressRunNow(user)
    const run = await screen.findByRole('button', { name: 'Run in Live mode' })
    mode = null
    await user.click(run)
    const again = await screen.findByRole('dialog', { name: 'Run Opening range breakout?' })
    expect(again).toHaveTextContent('Nothing has run yet. OpenAlgo could not check')
    expect(api.executeWorkflow).not.toHaveBeenCalled()
  })
})
