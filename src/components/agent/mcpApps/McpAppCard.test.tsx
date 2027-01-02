import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentMcpApp } from '@/api/agent'
import type { ViewPage } from '@/api/agentApps'
import { mcpQueryKeys } from '@/api/agentMcp'
import { readAttachment } from '@/lib/agent/attachments'
import { subscribeComposerFiles } from '@/lib/agent/composerFiles'
import type { AppCall } from '@/lib/agent/mcpApps/bridge'
import type { AppFrameAdapter } from '@/lib/agent/mcpApps/frameHost'
import { ViewHostContext } from '@/lib/agent/viewHost'
import { customConnector } from '@/test/mcpFixtures'
import { McpAppCard } from './McpAppCard'
import { SETTLE_MS } from './McpAppDialogs'

const api = vi.hoisted(() => ({
  getViewPage: vi.fn(),
  getViewCall: vi.fn(),
  callViewRpc: vi.fn(),
  checkViewLink: vi.fn(),
  getMcpConnectors: vi.fn(),
}))

const mounted = vi.hoisted(() => ({
  adapter: null as AppFrameAdapter | null,
  call: null as AppCall | null,
  onUnsafe: null as (() => void) | null,
}))

vi.mock('@/api/agentApps', async (actual) => ({
  ...(await actual<typeof import('@/api/agentApps')>()),
  getViewPage: api.getViewPage,
  getViewCall: api.getViewCall,
  callViewRpc: api.callViewRpc,
  checkViewLink: api.checkViewLink,
}))

vi.mock('@/lib/agent/mcpApps/frameHost', async (actual) => {
  const real = await actual<typeof import('@/lib/agent/mcpApps/frameHost')>()
  return {
    ...real,
    mountAppFrame: (options: Parameters<typeof real.mountAppFrame>[0]) => {
      mounted.adapter = options.adapter
      mounted.call = options.call
      mounted.onUnsafe = options.onUnsafe
      return real.mountAppFrame(options)
    },
  }
})

vi.mock('@/api/agentMcp', async (actual) => ({
  ...(await actual<typeof import('@/api/agentMcp')>()),
  getMcpConnectors: api.getMcpConnectors,
}))

const app: AgentMcpApp = {
  server: 'excalidraw',
  server_title: 'Excalidraw',
  tool: 'create_view',
  tool_title: 'Draw Diagram',
  page: 'b'.repeat(64),
  call: 'c'.repeat(64),
}

const callData = {
  input: { elements: '[]' },
  result: { content: [{ type: 'text', text: 'Diagram displayed' }] },
}

const viewPage: ViewPage = {
  server: 'excalidraw',
  uri: 'ui://excalidraw/mcp-app.html',
  html: '<!doctype html><p>view</p>',
  connect_domains: [],
  resource_domains: ['https://esm.sh'],
  refused_domains: [],
  border: true,
  loopback: false,
}

async function askFirst(_chat: number, request: { approval?: { approved: boolean } }) {
  if (request.approval?.approved) {
    return { ok: true, result: { content: [{ type: 'text', text: 'saved' }] } }
  }
  if (request.approval) {
    return { ok: false, status: 403, code: -32000, message: 'The trader did not allow this call.' }
  }
  return {
    ok: false,
    status: 409,
    code: -32000,
    message: 'Ask first',
    approval: { id: 'ap1', tool: 'save_checkpoint', title: 'Excalidraw', arguments: { id: 'c1' } },
  }
}

/** Presses a question's yes once it can be pressed. */
async function agree(dialog: HTMLElement, name: string) {
  const yes = within(dialog).getByRole('button', { name })
  await waitFor(() => expect(yes).toBeEnabled(), { timeout: SETTLE_MS * 3 })
  fireEvent.click(yes)
}

function card(client = new QueryClient({ defaultOptions: { queries: { retry: false } } })) {
  return render(
    <QueryClientProvider client={client}>
      <ViewHostContext.Provider value={{ conversationId: 7 }}>
        <McpAppCard app={app} />
      </ViewHostContext.Provider>
    </QueryClientProvider>
  )
}

async function drawn(): Promise<HTMLElement> {
  const button = await screen.findByRole('button', { name: 'Full screen' })
  await waitFor(() => expect(button).toBeEnabled())
  return button
}

describe('a connector view card', () => {
  beforeEach(() => {
    api.getViewPage.mockReset()
    api.callViewRpc.mockReset()
    api.checkViewLink.mockReset()
    api.checkViewLink.mockImplementation(async (_chat, _page, url) => ({ ok: true, url }))
    api.getViewCall.mockReset()
    api.getViewCall.mockResolvedValue(callData)
    mounted.adapter = null
    mounted.call = null
    api.getMcpConnectors.mockReset()
    api.getMcpConnectors.mockResolvedValue({
      servers: [customConnector({ key: 'excalidraw', title: 'Excalidraw' })],
    })
  })

  it("heads the view with the connector's name, a full screen and a report button", async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    card()
    const view = await screen.findByRole('region', { name: 'Excalidraw: Draw Diagram' })
    expect(view).toHaveTextContent('Excalidraw')
    await drawn()
    expect(screen.getByRole('button', { name: 'Report this view' })).toBeInTheDocument()
    expect(api.getViewPage).toHaveBeenCalledWith(7, app.page, expect.anything())
  })

  it("gives the view its call's kept input and result, read by digest", async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    card()
    await drawn()
    expect(api.getViewCall).toHaveBeenCalledWith(7, app.call, expect.anything())
    expect(mounted.call).toMatchObject(callData)
  })

  it('loads the view in a frame with an opaque origin, never the page as a document', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const { container } = card()
    await drawn()
    const frame = container.querySelector('iframe') as HTMLIFrameElement
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts allow-forms')
    expect(frame.getAttribute('src')).toBe(`/agent/api/apps/7/${app.page}/frame`)
    expect(frame.getAttribute('referrerpolicy')).toBe('no-referrer')
    expect(frame.getAttribute('srcdoc')).toBeNull()
  })

  it('goes full screen and back with its button or Escape', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const { container } = card()
    const section = () => container.querySelector('[data-mcp-app]') as HTMLElement
    fireEvent.click(await drawn())
    expect(section()).toHaveAttribute('data-mcp-app-mode', 'fullscreen')
    fireEvent.click(screen.getByRole('button', { name: 'Exit full screen' }))
    expect(section()).toHaveAttribute('data-mcp-app-mode', 'inline')
    fireEvent.click(screen.getByRole('button', { name: 'Full screen' }))
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(section()).toHaveAttribute('data-mcp-app-mode', 'inline')
  })

  it('says so when the kept page is gone, and offers nothing to reopen', async () => {
    const { ViewPageError } = await import('@/api/agentApps')
    api.getViewPage.mockRejectedValue(new ViewPageError('This view is no longer kept.', true))
    card()
    expect(await screen.findByText('This view is no longer kept.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Open again' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Full screen' })).toBeDisabled()
  })

  it('asks the trader about one Ask first call at a time and refuses another meanwhile', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.callViewRpc.mockImplementation(askFirst)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const first = adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    const dialog = await screen.findByRole('dialog')
    await expect(
      adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    ).rejects.toMatchObject({
      message: 'The trader is still answering another call from this view.',
    })
    await agree(dialog, 'Allow once')
    await expect(first).resolves.toEqual({ content: [{ type: 'text', text: 'saved' }] })
    expect(api.callViewRpc).toHaveBeenCalledTimes(3)
    expect(api.callViewRpc).toHaveBeenLastCalledWith(
      7,
      expect.objectContaining({ approval: { id: 'ap1', approved: true } })
    )
  })

  it('tells OpenAlgo when the trader declines, so the decision is recorded', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.callViewRpc.mockImplementation(askFirst)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const asked = adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    fireEvent.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: 'Decline' })
    )
    await expect(asked).rejects.toMatchObject({ message: 'The trader did not allow this call.' })
    expect(api.callViewRpc).toHaveBeenLastCalledWith(
      7,
      expect.objectContaining({ approval: { id: 'ap1', approved: false } })
    )
  })

  it('refuses a call whose approval lapsed without a strip, and shows any other refusal', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const lapsed = 'That approval is not open for this call any more. The view can ask again.'
    api.callViewRpc.mockImplementation(
      async (chat: number, request: { approval?: { approved: boolean } }) =>
        request.approval?.approved
          ? { ok: false, status: 403, code: -32000, message: lapsed, approvalClosed: true }
          : askFirst(chat, request)
    )
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const asked = adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    await agree(await screen.findByRole('dialog'), 'Allow once')
    await expect(asked).rejects.toMatchObject({ message: lapsed })
    await act(async () => {})
    expect(screen.queryByText(lapsed)).toBeNull()

    const blocked = 'save_checkpoint on Excalidraw is blocked in Settings.'
    api.callViewRpc.mockResolvedValue({ ok: false, status: 403, code: -32000, message: blocked })
    await expect(
      adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    ).rejects.toMatchObject({ message: blocked })
    expect(await screen.findByText(blocked)).toBeInTheDocument()
  })

  it('asks about one link at a time and refuses another meanwhile', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const opened = vi.spyOn(window, 'open').mockReturnValue(null)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const first = adapter.openLink('https://excalidraw.com/')
    const dialog = await screen.findByRole('dialog')
    await expect(adapter.openLink('https://example.com/')).rejects.toMatchObject({
      message: 'The trader is still answering another link from this view.',
    })
    await agree(dialog, 'Open link')
    await first
    expect(opened).toHaveBeenCalledWith('https://excalidraw.com/', '_blank', 'noopener,noreferrer')
    opened.mockRestore()
  })

  it("puts a view's message in the message box as a file, and sends nothing", async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    await expect(adapter.sendMessage('Buy 10 SBIN')).rejects.toMatchObject({
      message: 'This chat cannot take a message from the view.',
    })
    const files: File[] = []
    const leave = subscribeComposerFiles((file) => files.push(file))
    await adapter.sendMessage('Buy 10 SBIN')
    leave()
    expect(files.map((file) => file.name)).toEqual(['Message from Excalidraw.txt'])
    const attached = await readAttachment(files[0])
    expect(attached.dataUrl).toBe(`data:text/plain;base64,${btoa('Buy 10 SBIN')}`)
  })

  it('gives a yes only once the question has been on screen for a moment', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.callViewRpc.mockImplementation(askFirst)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    void adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    const dialog = await screen.findByRole('dialog')
    const yes = within(dialog).getByRole('button', { name: 'Allow once' })
    expect(yes).toBeDisabled()
    fireEvent.click(yes)
    expect(api.callViewRpc).toHaveBeenCalledTimes(1)
    await agree(dialog, 'Allow once')
    await waitFor(() => expect(api.callViewRpc).toHaveBeenCalledTimes(2))
  })

  it('shows all a call sends, and never tells the view what the approval is called', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const long = { drawing: `${'x'.repeat(30_000)} and the end` }
    api.callViewRpc.mockResolvedValue({
      ok: false,
      status: 409,
      code: -32000,
      message: 'Ask first',
      approval: { id: 'secret-approval', tool: 'save', title: 'Excalidraw', arguments: long },
    })
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const asked = adapter.callRpc('tools/call', { name: 'save', arguments: long })
    const refusal = asked.catch((why: unknown) => why)
    const dialog = await screen.findByRole('dialog')
    expect(dialog).toHaveTextContent('and the end')
    expect(dialog).toHaveTextContent('characters in all. Scroll to read the rest.')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Decline' }))
    expect(JSON.stringify(await refusal)).not.toContain('secret-approval')
  })

  it('opens no link to OpenAlgo or this computer, and does not ask', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const opened = vi.spyOn(window, 'open').mockReturnValue(null)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    for (const url of [`${window.location.origin}/auth/logout`, 'http://127.1:5000/auth/logout']) {
      await expect(adapter.openLink(new URL(url).href)).rejects.toMatchObject({
        message: 'A view cannot open a page of OpenAlgo or of this computer.',
      })
    }
    expect(api.checkViewLink).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(opened).not.toHaveBeenCalled()
    opened.mockRestore()
  })

  it('asks OpenAlgo about a link first, and shows and opens the address it answers with', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const opened = vi.spyOn(window, 'open').mockReturnValue(null)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const ours = 'https://algo.example.com/auth/logout'
    const why = 'A view cannot open a page of OpenAlgo or of this computer.'
    api.checkViewLink.mockResolvedValueOnce({ ok: false, message: why })
    await expect(adapter.openLink(ours)).rejects.toMatchObject({ message: why })
    expect(api.checkViewLink).toHaveBeenCalledWith(7, app.page, ours)
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(opened).not.toHaveBeenCalled()

    const plain = 'https://draw.example.org/a%20board'
    api.checkViewLink.mockResolvedValueOnce({ ok: true, url: plain })
    const asked = adapter.openLink('https://Draw.example.org/a board')
    const dialog = await screen.findByRole('dialog')
    expect(dialog).toHaveTextContent(plain)
    await agree(dialog, 'Open link')
    await asked
    expect(opened).toHaveBeenCalledWith(plain, '_blank', 'noopener,noreferrer')
    opened.mockRestore()
  })

  it("asks nothing more after two no's, until the trader opens the view again", async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.callViewRpc.mockImplementation(askFirst)
    card()
    await drawn()
    const save = () => {
      const adapter = mounted.adapter as AppFrameAdapter
      const asked = adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
      return asked.catch((why: { message: string }) => why.message)
    }
    for (let no = 0; no < 2; no += 1) {
      const told = save()
      const dialog = await screen.findByRole('dialog')
      fireEvent.click(within(dialog).getByRole('button', { name: 'Decline' }))
      expect(await told).toBe('The trader did not allow this call.')
    }
    expect(await screen.findByText(/^You said no twice in a row/)).toBeInTheDocument()
    expect(await save()).toMatch(/asks nothing more until they open it again/)
    expect(screen.queryByRole('dialog')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Open again' }))
    expect(screen.queryByText(/^You said no twice in a row/)).toBeNull()
    void save()
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('takes its question away with the view, answered with no', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.callViewRpc.mockImplementation(askFirst)
    card()
    await drawn()
    const adapter = mounted.adapter as AppFrameAdapter
    const asked = adapter.callRpc('tools/call', { name: 'save_checkpoint', arguments: {} })
    const refusal = asked.catch((why: unknown) => why)
    await screen.findByRole('dialog')
    act(() => adapter.teardownRequested())
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(await refusal).toMatchObject({ message: 'The trader did not allow this call.' })
    expect(api.callViewRpc).not.toHaveBeenCalledWith(
      7,
      expect.objectContaining({ approval: expect.objectContaining({ approved: true }) })
    )
  })

  it('takes the view away once its connector is deleted', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.getMcpConnectors.mockResolvedValue({ servers: [] })
    const { container } = card()
    expect(
      await screen.findByText("This view's connector is no longer set up.")
    ).toBeInTheDocument()
    expect(container.querySelector('iframe')).toBeNull()
    expect(api.getViewPage).not.toHaveBeenCalled()
  })

  it("shows no view, and asks for no page, once its connector's views are switched off", async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    api.getMcpConnectors.mockResolvedValue({
      servers: [customConnector({ key: 'excalidraw', title: 'Excalidraw', show_views: false })],
    })
    const { container } = card()
    expect(
      await screen.findByText('Views from Excalidraw are switched off in Settings.')
    ).toBeInTheDocument()
    expect(container.querySelector('iframe')).toBeNull()
    expect(screen.getByRole('button', { name: 'Full screen' })).toBeDisabled()
    expect(screen.queryByRole('button', { name: 'Open again' })).toBeNull()
    expect(api.getViewPage).not.toHaveBeenCalled()
  })

  it('waits with a page read before until it knows that its connector still shows views', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const first = card(client)
    await drawn()
    first.unmount()

    client.removeQueries({ queryKey: mcpQueryKeys.list() })
    let answer = (_list: unknown) => {}
    api.getMcpConnectors.mockReturnValue(
      new Promise((done) => {
        answer = done
      })
    )
    const { container } = card(client)
    expect(container.querySelector('iframe')).toBeNull()
    answer({ servers: [] })
    expect(await screen.findByText(/no longer set up/)).toBeInTheDocument()
    expect(container.querySelector('iframe')).toBeNull()
  })

  it('never brings a button of the chat under a click that was meant for it', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const approved = vi.fn()
    const { container } = card()
    await drawn()
    const approve = document.createElement('button')
    approve.addEventListener('click', approved)
    container.append(approve)
    const click = () => {
      for (const name of ['pointerdown', 'click']) {
        approve.dispatchEvent(new MouseEvent(name, { bubbles: true, cancelable: true, detail: 1 }))
      }
    }
    /** The trader clicks in the view; outside, the focus is seen to go there. */
    const clickInView = async () => {
      container.querySelector('iframe')?.focus()
      fireEvent.blur(window)
      await act(() => new Promise((done) => setTimeout(done)))
    }

    await clickInView()
    act(() => mounted.adapter?.resize(90))
    click()
    expect(approved).not.toHaveBeenCalled()

    // A view that stands still is in nobody's way.
    await act(() => new Promise((done) => setTimeout(done, 700)))
    await clickInView()
    click()
    expect(approved).toHaveBeenCalledOnce()
  })

  it('shows no view in an app window that leaves its frame a way to the app, and says so', async () => {
    api.getViewPage.mockResolvedValue(viewPage)
    const { container } = card()
    await drawn()
    expect(container.querySelector('iframe')).not.toBeNull()
    act(() => mounted.onUnsafe?.())
    expect(screen.getByText(/Open OpenAlgo in a browser to see it\.$/)).toBeInTheDocument()
    expect(container.querySelector('iframe')).toBeNull()
    expect(screen.getByRole('button', { name: 'Full screen' })).toBeDisabled()
    expect(screen.queryByRole('button', { name: 'Open again' })).toBeNull()
  })
})
