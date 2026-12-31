import type { McpAuthMethod } from '@/api/agentMcp'
import type { HeaderDraft } from './mcpHeaders'

export const METHOD_LABEL: Record<McpAuthMethod, string> = {
  header: 'API key or token in a header',
  none: 'No sign-in',
}

export const METHOD_TEXT: Record<McpAuthMethod, string> = {
  header: 'A key or token from the service, sent in a header with every call.',
  none: 'The server answers anyone who has its address.',
}

/** The sign-in a form is about to save, before it is sent. */
export interface SignInDraft {
  method: McpAuthMethod
  headers: HeaderDraft[]
}

/** Why the sign-in part of a form cannot be sent, or null. */
export function signInDraftProblem(draft: SignInDraft): string | null {
  if (draft.method === 'header' && !draft.headers.some((row) => row.name.trim()))
    return 'Add the header that carries the key, and its value.'
  return null
}
