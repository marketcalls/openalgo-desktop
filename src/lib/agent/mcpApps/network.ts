/**
 * Desktop: what a connector's view may reach, as OpenAlgo decided it, and the
 * links it may ask the trader to open.
 */

import type { ViewPage } from '@/api/agentApps'
import { type AppNetwork, appNetwork } from './csp'

/** A view's hosts: those OpenAlgo lets its frame reach, and those it was refused. */
export function viewNetwork(page: ViewPage): AppNetwork {
  const network = appNetwork(
    { connect: page.connect_domains, resources: page.resource_domains },
    { loopback: page.loopback, own: window.location.origin }
  )
  return { ...network, refused: [...page.refused_domains, ...network.refused] }
}

/** Every name and number of this computer, as `URL` writes them. */
function isThisComputer(hostname: string): boolean {
  const host = hostname.replace(/\.$/, '')
  return (
    /(^|\.)localhost$/.test(host) ||
    /^(127(\.\d+){3}|0\.0\.0\.0)$/.test(host) ||
    /^\[(::1?|::ffff:(7f[0-9a-f]{2}:[0-9a-f]{1,4}|0:0))\]$/.test(host)
  )
}

function portOf(url: URL): string {
  return url.port || (url.protocol === 'https:' ? '443' : '80')
}

/**
 * Whether a link a view asks for leads to OpenAlgo, or to this computer when
 * the view's connector is elsewhere.
 *
 * Security: a link the trader opens arrives at OpenAlgo like an address they
 * typed, sign-in and all, and some addresses do something (the sign-out does).
 * So a stranger's page never gets to name one, whatever the trader would say.
 *
 * @param url - The link, already checked by `openableLink`.
 * @param loopback - The view's connector runs on this computer.
 * @param own - The address this page of OpenAlgo's was loaded from.
 */
export function leadsToOpenAlgo(url: string, loopback: boolean, own = window.location.href) {
  const [to, here] = [new URL(url), new URL(own)]
  if (isThisComputer(to.hostname)) {
    return !loopback || !isThisComputer(here.hostname) || portOf(to) === portOf(here)
  }
  return to.hostname.replace(/\.$/, '') === here.hostname.replace(/\.$/, '')
}
