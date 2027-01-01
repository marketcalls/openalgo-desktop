/**
 * For a change sent to OpenAlgo on this computer. TanStack Query holds a
 * mutation back while the browser believes it is offline and sends it later;
 * this server answers without the internet, and a permission the trader gives
 * or takes back must not wait in a queue.
 */
export const SENT_AT_ONCE = { networkMode: 'always' } as const
