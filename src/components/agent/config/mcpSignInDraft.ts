import type { McpAuthMethod, McpConnector, McpOwnClient, McpProbe } from '@/api/agentMcp'
import { type HeaderDraft, headersFromSaved } from './mcpHeaders'

export const METHOD_LABEL: Record<McpAuthMethod, string> = {
  oauth: 'Sign in (OAuth)',
  auto: 'Auto-connect',
  header: 'API key or token in a header',
  none: 'No sign-in',
}

export const METHOD_TEXT: Record<McpAuthMethod, string> = {
  oauth: 'Sign in at the service in your browser. OpenAlgo keeps the sign-in and renews it.',
  auto: 'OpenAlgo gets its own access with a client ID and secret you created at the service. No one signs in.',
  header: 'A key or token from the service, sent in a header with every call.',
  none: 'The server answers anyone who has its address.',
}

/** As which app OpenAlgo signs in: one it registers itself, or one the trader created. */
export type OAuthClientChoice = 'register' | 'own'

/** What a server's sign-in offers, as OpenAlgo found it. Nothing is known of a saved connector's. */
export type SignInOffer = Partial<
  Pick<
    McpProbe,
    | 'registration'
    | 'client_credentials'
    | 'provider'
    | 'token_host'
    | 'sign_in_refused'
    | 'callback'
  >
>

/** The sign-in a form is about to save, before it is sent. */
export interface SignInDraft {
  method: McpAuthMethod
  client: OAuthClientChoice
  clientId: string
  /** Write-only: typed once, sent once, never rendered. */
  clientSecret: string
  headers: HeaderDraft[]
}

export function newSignInDraft(
  method: McpAuthMethod,
  headers: HeaderDraft[],
  client: OAuthClientChoice = 'register'
): SignInDraft {
  return { method, client, clientId: '', clientSecret: '', headers }
}

/** Another way for a saved connector, with the headers it has. A sign-in sends its own Authorization. */
export function draftFor(method: McpAuthMethod, connector: McpConnector): SignInDraft {
  const signsIn = method === 'oauth' || method === 'auto'
  const kept = headersFromSaved(connector.headers).filter(
    (row) => !signsIn || row.name.toLowerCase() !== 'authorization'
  )
  return newSignInDraft(method, kept)
}

/** Whether the draft signs in as a client the trader created. */
export function usesOwnClient(draft: SignInDraft): boolean {
  return draft.method === 'auto' || (draft.method === 'oauth' && draft.client === 'own')
}

/** That client as it is sent, or nothing. */
export function ownClientOf(draft: SignInDraft): { client?: McpOwnClient } {
  if (!usesOwnClient(draft)) return {}
  const secret = draft.clientSecret.trim()
  return { client: { id: draft.clientId.trim(), ...(secret ? { secret } : {}) } }
}

/** Why the sign-in part of a form cannot be sent, or null. */
export function signInDraftProblem(draft: SignInDraft): string | null {
  if (draft.method === 'auto' && (!draft.clientId.trim() || !draft.clientSecret.trim()))
    return 'Enter the client ID and secret you created at the service.'
  if (usesOwnClient(draft) && !draft.clientId.trim())
    return "Enter your OAuth client's ID, as the service shows it."
  if (draft.method === 'header' && !draft.headers.some((row) => row.name.trim()))
    return 'Add the header that carries the key, and its value.'
  return null
}
