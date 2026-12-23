/**
 * The Python Strategy Host (`/python`) is not part of this version of OpenAlgo
 * Desktop (maintainer, 2026-10-12), nor are the pandas backtesters (Portfolio
 * Backtester, SIP Backtester, Portfolio Analyzer; 2026-10-03). Nothing a
 * trader can click may lead to them: no navigation or menu entry, no route, no
 * link.
 *
 * The Agent (`/agent`) came back in 1.0.4 (maintainer, 2026-10-27), as a page
 * with its route, its server path and its navigation entry in one change.
 * Flow (`/flow`) came in 1.0.5 (maintainer, 2026-10-29) the same way.
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { nodeTypes } from '@/components/flow/nodes'
import { desktopProfileMenuItems } from '@/lib/desktop'
import { tools } from '@/lib/tools'
import { bottomNavItems, navGroups, navItems, profileMenuItems } from './navigation'

const SRC_DIR = join(process.cwd(), 'src')
const REMOVED = /^\/(python|portfolio-backtester|sip-backtester|portfolio-analyzer)(\/|$)/
const REMOVED_LABEL = /\b(python|backtester|portfolio analyzer)\b/i

/** Every non-test source file under src/. */
function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return sources(path)
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : []
  })
}

function routerPaths(): string[] {
  const app = readFileSync(join(SRC_DIR, 'App.tsx'), 'utf8')
  return [...app.matchAll(/<Route\s[^>]*path="([^"]+)"/g)].map((m) => m[1])
}

describe('removed from this version: the Python Strategy Host and the pandas backtesters', () => {
  it('has no navigation, rail, phone or profile menu entry for them', () => {
    const menus = {
      navItems,
      bottomNavItems,
      navGroups: navGroups.flatMap((group) => group.items),
      profileMenuItems,
      desktopProfileMenuItems,
      tools: tools.map(({ href, title }) => ({ href, label: title })),
    }
    for (const [menu, items] of Object.entries(menus)) {
      for (const item of items) {
        expect(item.href, `${menu}: ${item.label}`).not.toMatch(REMOVED)
        expect(item.label, `${menu}: ${item.href}`).not.toMatch(REMOVED_LABEL)
      }
    }
  })

  it('declares no route for them in the router', () => {
    const paths = routerPaths()
    // The parse found the router, so an empty list cannot pass by accident.
    expect(paths).toContain('/trading')
    expect(paths).toContain('*')
    expect(paths.filter((path) => REMOVED.test(path))).toEqual([])
  })

  it('links to them from no page, card, menu or button', () => {
    const offenders = sources(SRC_DIR).filter((file) =>
      /['"`]\/(python|portfolio-backtester|sip-backtester|portfolio-analyzer)(\/|['"`?#])/.test(
        readFileSync(file, 'utf8')
      )
    )
    expect(offenders).toEqual([])
  })
})

describe('the Agent is a page of this version', () => {
  it('has its route, its profile menu entry and its place in the rail', () => {
    expect(routerPaths()).toContain('/agent')
    const terminals = navGroups.find((group) => group.label === 'Terminals')
    expect(terminals?.items.map((item) => item.href)).toContain('/agent')
    expect(profileMenuItems.map((item) => item.href)).toContain('/agent')
    expect(profileMenuItems.find((item) => item.href === '/agent')?.label).toBe('Agent')
  })
})

describe('Flow is a page of this version', () => {
  it('has the three routes and the profile menu entry the web has', () => {
    const paths = routerPaths()
    expect(paths.filter((path) => path.startsWith('/flow')).sort()).toEqual([
      '/flow',
      '/flow/editor/:id',
      '/flow/shortcuts',
    ])
    expect(profileMenuItems.find((item) => item.href === '/flow')?.label).toBe('Flow Editor')
  })

  it('advertises on the Home page the node count the palette ships (parity D-55)', () => {
    const home = readFileSync(join(SRC_DIR, 'components', 'public', 'HomeDesks.tsx'), 'utf8')
    const advertised = Number(home.match(/wire (\d+) node types/)?.[1])
    expect(advertised).toBe(Object.keys(nodeTypes).length)
  })
})

describe('desktop-only pages keep a place in the navigation', () => {
  it('lists Server Settings in the rail and the phone menu, just before Admin', () => {
    const system = navGroups.find((group) => group.label === 'System')
    const hrefs = system?.items.map((item) => item.href) ?? []
    expect(hrefs.indexOf('/settings/server')).toBe(hrefs.indexOf('/admin') - 1)
    expect(routerPaths()).toContain('/settings/server')
  })
})
