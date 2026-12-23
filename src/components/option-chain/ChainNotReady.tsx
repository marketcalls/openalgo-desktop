import { ApiKeyNotice, ExpiryLookupNotice } from '@/components/tools/ExpiryLookupNotice'
import type { ExpiryLookup } from '@/hooks/useExpiryLookup'

/**
 * What stands where the chain would when none is on its way: a missing API
 * key, no underlying yet, or an expiry lookup that ended without dates.
 *
 * Desktop: the web's page has no such state (TOOLS-01, TOOLS-02).
 */
export function ChainNotReady({ apiKey, lookup }: { apiKey: string | null; lookup: ExpiryLookup }) {
  if (!apiKey) return <ApiKeyNotice />
  if (lookup.phase === 'idle') {
    return (
      <p className="px-4 py-16 text-center text-sm text-text-2 md:py-24">
        Select an underlying to load its expiry dates.
      </p>
    )
  }
  return <ExpiryLookupNotice lookup={lookup} />
}
