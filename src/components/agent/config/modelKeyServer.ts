/**
 * Desktop: a saved model key stays with the server it was given for. The
 * server refuses an edit that keeps a model's own key for an address on
 * another server (`src-tauri/src/agent/models/service.rs`, `own_key_stays`),
 * and sends the key shared by every model of a kind only to the server it was
 * entered for (`models/key_server.rs`). The forms say so before anything is
 * sent. The web keeps the key and sends it to the new server.
 */

import type { AgentModel, ApiKeyScope, ProviderKind } from '@/api/agent'
import { sameServer } from './mcpServerMove'

/** The sentence the server refuses such an edit with. */
export const KEY_STAYS =
  "The new address is on a different server. Enter this model's API key again: OpenAlgo does not send a saved key to another server. If that server needs no key, remove this model and add it again."

/** Why `model` cannot be saved for `baseUrl` with what was typed, or null. */
export function movedModelKeyProblem(
  model: Pick<AgentModel, 'api_key_source' | 'base_url'>,
  baseUrl: string,
  typedKey: string,
  scope: ApiKeyScope
): string | null {
  if (!model.api_key_source?.startsWith('model:')) return null
  if (typedKey && scope === 'model') return null
  return sameServer(model.base_url ?? '', baseUrl) ? null : KEY_STAYS
}

/** Whether `model` runs on the key shared by every model of its kind. */
function usesSharedKey(model: AgentModel, kind: ProviderKind): boolean {
  return model.has_api_key && model.api_key_source === `provider:${kind}`
}

/** Whether the shared key of `kind` is one for the server at `baseUrl`. */
export function sharedKeyAnswers(
  models: AgentModel[],
  kind: ProviderKind,
  baseUrl: string
): boolean {
  return models.some(
    (model) => usesSharedKey(model, kind) && sameServer(model.base_url ?? '', baseUrl)
  )
}

/**
 * The model that uses the shared key of `kind` at another server than
 * `baseUrl`, and that server, or null. Such a key is not sent to `baseUrl`,
 * and a new one entered there cannot take its place. `except` is the model
 * being edited. An address that is not whole yet is at no other server.
 */
export function sharedKeyElsewhere(
  models: AgentModel[],
  kind: ProviderKind,
  baseUrl: string,
  except?: number
): { name: string; server: string } | null {
  if (!URL.canParse(baseUrl.trim())) return null
  const user = models.find(
    (model) =>
      model.id !== except &&
      usesSharedKey(model, kind) &&
      URL.canParse(model.base_url ?? '') &&
      !sameServer(model.base_url ?? '', baseUrl)
  )
  return user ? { name: user.display_name, server: new URL(user.base_url ?? '').origin } : null
}
