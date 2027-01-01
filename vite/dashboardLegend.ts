import type { Plugin } from 'vite'

/** Desktop only: the web draws the library's legend as it is. */
const LEGEND_MODULE = /[\\/]@openuidev[\\/]dashboard-library[\\/]dist[\\/].*[\\/]Legend\.mjs$/
const ANCHOR = 'className: "openui-dashboard-legend-more-anchor",'

/**
 * The legend's "More" button stands in a `role="list"` without being an item
 * of it, which a screen reader cannot count. Its holder becomes one.
 */
export function legendMoreItem(code: string, id: string): string | null {
  if (!LEGEND_MODULE.test(id)) return null
  const found = code.split(ANCHOR).length - 1
  if (found !== 1) {
    throw new Error(
      `${id} holds ${found} of ${ANCHOR}, not 1: check its legend before upgrading @openuidev/dashboard-library`
    )
  }
  return code.replace(ANCHOR, `${ANCHOR} role: "listitem",`)
}

/** Vite and Vitest plugin applying {@link legendMoreItem}. */
export function dashboardLegend(): Plugin {
  return {
    name: 'dashboard-legend-more-item',
    enforce: 'pre',
    transform(code, id) {
      const changed = legendMoreItem(code, id.split('?')[0])
      return changed === null ? null : { code: changed, map: null }
    },
  }
}
