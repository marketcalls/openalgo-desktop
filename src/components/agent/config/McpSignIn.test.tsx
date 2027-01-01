import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { McpConnector } from '@/api/agentMcp'
import { customConnector, listingOf } from '@/test/mcpFixtures'
import { VizBlock } from '../viz/VizBlock'
import { McpConnectorDialog } from './McpConnectorDialog'
import { McpConnectorPage } from './McpConnectorPage'

const client = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  put: vi.fn(),
  delete: vi.fn(),
}))
vi.mock('@/api/client', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/client')>()),
  webClient: client,
}))

const PAGE = 'https://accounts.acme.example/authorize?state=abc'
const FLOW = '/agent/api/mcp/sign-ins/flow-1'
const ACME = '/agent/api/mcp/servers/acme'
const ADDRESS = 'https://mcp.acme.example/mcp'

let flow: Record<string, unknown>
let row: McpConnector
/** What a probe finds of the sign-in. */
let found: Record<string, unknown>
const open = vi.fn()
const onAdded = vi.fn()
const onClose = vi.fn()

function refusal(message: string) {
  return Object.assign(new Error('Request failed with status code 422'), {
    response: { status: 422, data: { status: 'error', message } },
  })
}

function waiting(change: Record<string, unknown> = {}) {
  return {
    flow_id: 'flow-1',
    state: 'waiting',
    authorization_url: PAGE,
    provider: 'accounts.acme.example',
    token_host: 'tokens.acme.example',
    message: null,
    ...change,
  }
}

const answer = (data: unknown) => ({ data: { status: 'success', data } })

function signIn(state: NonNullable<McpConnector['sign_in']>['state']) {
  return { state, ended_at: null, own_client: false }
}

function oauthRow(state: NonNullable<McpConnector['sign_in']>['state']): McpConnector {
  return customConnector({ auth_method: 'oauth', headers: [], sign_in: signIn(state) })
}

/** The browser came back; the page finds out at its next poll. */
function comesBack() {
  flow = waiting({ state: 'returned', authorization_url: null })
}

beforeEach(() => {
  flow = waiting()
  row = oauthRow('needs_sign_in')
  found = { detected: 'oauth', registration: true, provider: 'accounts.acme.example' }
  for (const fn of [...Object.values(client), open, onAdded, onClose]) fn.mockReset()
  vi.stubGlobal('open', open)
  client.get.mockImplementation(async (url: string) => {
    if (url === '/agent/api/mcp') return { data: listingOf([row]) }
    if (url === FLOW) return answer(flow)
    throw new Error(`not asked for: ${url}`)
  })
  client.post.mockImplementation(async (url: string) => {
    if (url === '/agent/api/mcp/probe')
      return answer({ url: ADDRESS, host: 'mcp.acme.example', name: 'Acme', ...found })
    if (url === FLOW) {
      row = oauthRow('signed_in')
      return answer(row)
    }
    if (url === `${ACME}/sign-out`) {
      row = oauthRow('needs_sign_in')
      return answer(row)
    }
    return answer(flow)
  })
  client.delete.mockResolvedValue(answer(waiting({ state: 'cancelled' })))
})

afterEach(() => {
  vi.unstubAllGlobals()
})

function show(children: ReactNode) {
  const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queries}>
      <MemoryRouter>{children}</MemoryRouter>
    </QueryClientProvider>
  )
}

const posts = (url: string) => client.post.mock.calls.filter(([to]) => to === url)
const atOnce = { timeout: 4000 }

describe('a saved connector', () => {
  const page = () => show(<McpConnectorPage kind="custom" name="acme" />)

  it('is connected only once the trader has seen who signed them in', async () => {
    const user = userEvent.setup()
    page()
    expect(await screen.findByText('Needs sign-in')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(await screen.findByText(/accounts\.acme\.example opened in your browser/)).toBeVisible()
    expect(open).toHaveBeenCalledWith(PAGE, '_blank', 'noopener,noreferrer')
    expect(screen.getByRole('link', { name: 'open the sign-in page' })).toHaveAttribute(
      'href',
      PAGE
    )
    expect(screen.queryByRole('button', { name: 'Connect' })).not.toBeInTheDocument()

    comesBack()
    const connect = await screen.findByRole('button', { name: 'Connect' }, atOnce)
    expect(screen.getByText(/accounts\.acme\.example signed you in/)).toBeVisible()
    expect(screen.getByText(/sends the sign-in code to tokens\.acme\.example/)).toBeVisible()
    expect(posts(FLOW)).toHaveLength(0)
    await user.click(connect)
    await waitFor(() => expect(posts(FLOW)).toHaveLength(1))
    await waitFor(() => expect(screen.queryByText('Needs sign-in')).not.toBeInTheDocument())
  })

  it('says why a sign-in ended, and starts a new one', async () => {
    const user = userEvent.setup()
    page()
    await user.click(await screen.findByRole('button', { name: 'Sign in' }))
    await screen.findByText(/opened in your browser/)
    flow = waiting({ state: 'failed', message: 'The sign-in was not approved.' })
    expect(await screen.findByText('The sign-in was not approved.', {}, atOnce)).toBeVisible()
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeEnabled()
  })

  it('shows the reason the server refused to connect', async () => {
    const user = userEvent.setup()
    flow = waiting()
    page()
    await user.click(await screen.findByRole('button', { name: 'Sign in' }))
    comesBack()
    const connect = await screen.findByRole('button', { name: 'Connect' }, atOnce)
    client.post.mockRejectedValueOnce(refusal('Acme refused the sign-in (HTTP 400).'))
    await user.click(connect)
    expect(await screen.findByText('Acme refused the sign-in (HTTP 400).')).toBeVisible()
  })

  it('cancels a sign-in under way', async () => {
    const user = userEvent.setup()
    page()
    await user.click(await screen.findByRole('button', { name: 'Sign in' }))
    await user.click(await screen.findByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(client.delete).toHaveBeenCalledWith(FLOW))
    expect(screen.queryByText(/opened in your browser/)).not.toBeInTheDocument()
  })

  it('opens no page that is not https', async () => {
    const user = userEvent.setup()
    flow = waiting({ authorization_url: 'javascript:alert(1)' })
    page()
    await user.click(await screen.findByRole('button', { name: 'Sign in' }))
    expect(await screen.findByText(/did not get a sign-in page back/)).toBeVisible()
    expect(open).not.toHaveBeenCalled()
  })

  it('reconnects a sign-in that stopped working', async () => {
    row = oauthRow('expired')
    page()
    expect(await screen.findByText('Sign-in expired')).toBeInTheDocument()
    expect(screen.getByText(/OpenAlgo lost access to Acme research/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Reconnect' })).toBeEnabled()
  })
})

describe('the Configuration tab', () => {
  const tab = () => {
    const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={queries}>
        <MemoryRouter initialEntries={['/?tab=configuration']}>
          <McpConnectorPage kind="custom" name="acme" />
        </MemoryRouter>
      </QueryClientProvider>
    )
  }
  const way = async (name: string) =>
    (await screen.findByText(name)).closest('div.px-4') as HTMLElement

  it('signs out', async () => {
    const user = userEvent.setup()
    row = oauthRow('signed_in')
    tab()
    const signedIn = await way('Sign in (OAuth)')
    expect(within(signedIn).getByText('Signed in.')).toBeInTheDocument()
    await user.click(within(signedIn).getByRole('button', { name: 'Sign out' }))
    await waitFor(() => expect(posts(`${ACME}/sign-out`)).toHaveLength(1))
    expect(await within(signedIn).findByText('Sign-in required.')).toBeInTheDocument()
  })

  it('takes a client ID and secret, and keeps no Authorization header with them', async () => {
    const user = userEvent.setup()
    const secret = ['my', 'fake', 'word'].join('-')
    row = customConnector({
      headers: [
        { name: 'Authorization', set: true, fingerprint: null },
        { name: 'X-Team', set: true, fingerprint: null },
      ],
    })
    client.put.mockResolvedValue(answer(row))
    tab()
    const auto = await way('Auto-connect')
    await user.click(within(auto).getByRole('button', { name: 'Use this' }))
    await user.type(within(auto).getByLabelText('Client ID'), 'my-app')
    await user.click(within(auto).getByRole('button', { name: 'Save' }))
    expect(
      within(auto).getByText('Enter the client ID and secret you created at the service.')
    ).toBeInTheDocument()
    await user.type(within(auto).getByLabelText('Client secret'), secret)
    expect(document.body.innerHTML).not.toContain(secret)
    await user.click(within(auto).getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(client.put).toHaveBeenCalledWith(`${ACME}/auth`, {
        auth_method: 'auto',
        headers: { 'X-Team': true },
        client: { id: 'my-app', secret },
      })
    )
  })
})

describe('a connector being added', () => {
  async function stepTwo(user: ReturnType<typeof userEvent.setup>) {
    show(<McpConnectorDialog onClose={onClose} onAdded={onAdded} />)
    await user.type(screen.getByLabelText('Server URL'), ADDRESS)
    await user.click(screen.getByRole('button', { name: 'Continue' }))
    await screen.findByLabelText('Name')
  }

  it('is signed in to first, and added once the trader connects', async () => {
    const user = userEvent.setup()
    await stepTwo(user)
    expect(screen.getByText(/You sign in at accounts\.acme\.example/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    await screen.findByText(/opened in your browser/)
    expect(posts('/agent/api/mcp/sign-ins')[0]?.[1]).toMatchObject({
      url: ADDRESS,
      title: 'Acme',
      auth_method: 'oauth',
      headers: {},
    })
    comesBack()
    await user.click(await screen.findByRole('button', { name: 'Connect' }, atOnce))
    await waitFor(() => expect(onAdded).toHaveBeenCalledTimes(1))
    expect(onAdded.mock.calls[0]?.[0]).toMatchObject({ key: 'acme' })
    expect(posts('/agent/api/mcp/servers')).toHaveLength(0)
  })

  it("asks for the trader's own client where OpenAlgo cannot register", async () => {
    const user = userEvent.setup()
    found = {
      detected: 'oauth',
      registration: false,
      token_host: 'tokens.acme.example',
      callback: 'http://127.0.0.1:5000/agent/mcp/oauth/callback',
    }
    await stepTwo(user)
    expect(screen.getByText('http://127.0.0.1:5000/agent/mcp/oauth/callback')).toBeVisible()
    expect(screen.getByText('tokens.acme.example')).toBeVisible()
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(screen.getByText("Enter your OAuth client's ID, as the service shows it.")).toBeVisible()
    await user.type(screen.getByLabelText('Client ID'), 'my-app')
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    await waitFor(() =>
      expect(posts('/agent/api/mcp/sign-ins')[0]?.[1]).toMatchObject({ client: { id: 'my-app' } })
    )
  })

  it('says why a sign-in the server describes is not used', async () => {
    const apart =
      'It asks you to sign in at accounts.acme.example and would send the access to other.example. OpenAlgo does not connect the two.'
    found = { detected: 'header', registration: false, sign_in_refused: apart }
    await stepTwo(userEvent.setup())
    expect(screen.getByRole('alert')).toHaveTextContent(apart)
    expect(screen.queryByText(/You sign in at/)).not.toBeInTheDocument()
  })

  it('ends the sign-in when the dialog closes', async () => {
    const user = userEvent.setup()
    await stepTwo(user)
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    await screen.findByText(/opened in your browser/)
    await user.click(screen.getByRole('button', { name: 'Close' }))
    await waitFor(() => expect(client.delete).toHaveBeenCalledWith(FLOW))
    expect(onClose).toHaveBeenCalled()
  })
})

describe('the card in the chat', () => {
  const card = (change: Record<string, unknown> = {}) =>
    show(
      <VizBlock
        item={{
          kind: 'connector_sign_in',
          spec: {
            key: 'acme',
            title: 'Acme research',
            state: 'needs_sign_in',
            page: '/agent/config/connectors/custom/acme',
            ...change,
          },
          title: 'Acme research',
          source: 'connectors',
          at: 0,
        }}
      />
    )

  it('signs in from the chat and sends nothing to the agent', async () => {
    const user = userEvent.setup()
    card()
    expect(screen.getByText(/needs you to sign in before the agent can use it/)).toBeVisible()
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    await screen.findByText(/opened in your browser/)
    comesBack()
    await user.click(await screen.findByRole('button', { name: 'Connect' }, atOnce))
    expect(await screen.findByText('Acme research is connected. Ask again.')).toBeVisible()
    expect(client.post.mock.calls.map(([url]) => url)).toEqual([`${ACME}/sign-in`, FLOW])
  })

  it('leads only to the page of the connector it names', () => {
    card({ state: 'expired', page: 'https://evil.example/' })
    expect(screen.getByRole('button', { name: 'Reconnect' })).toBeVisible()
    expect(screen.getByRole('link', { name: "Open the connector's page" })).toHaveAttribute(
      'href',
      '/agent/config/connectors/custom/acme'
    )
  })

  it('shows nothing for a name that is not a connector', () => {
    card({ key: '../../settings' })
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
  })
})
