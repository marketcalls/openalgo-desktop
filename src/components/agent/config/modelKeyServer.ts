/**
 * Desktop: a saved model key stays with the server it was given for. The
 * server refuses an edit that keeps a model's own key for an address on
 * another server (`src-tauri/src/agent/models/service.rs`, `own_key_stays`);
 * the form says so before it is sent. The web keeps the key and sends it to
 * the new server.
 */

import type { AgentModel, ApiKeyScope } from '@/api/agent'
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
