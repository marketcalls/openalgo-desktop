import type { UpdateStatus } from '@/api/updates'

/** The update state of version 1.0.0 with 1.1.0 released, as the server answers it. */
export function updateStatus(over: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    current_version: '1.0.0',
    state: 'available',
    message: null,
    progress: null,
    offer: {
      version: '1.1.0',
      notes: '## 1.1.0\n\n- Faster option chain.',
      published_at: '2026-10-15T04:30:00Z',
      release_url: 'https://github.com/marketcalls/openalgo-desktop/releases/tag/v1.1.0',
    },
    package: 'mac_app',
    can_install: true,
    manual_reason: null,
    releases_url: 'https://github.com/marketcalls/openalgo-desktop/releases',
    checked_at: '2026-10-15T05:00:00Z',
    ...over,
  }
}
