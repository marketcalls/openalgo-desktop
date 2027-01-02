/**
 * The sections of /agent/config, in the order its section list shows them.
 * Each has its own address, /agent/config/<slug>, which the server also serves
 * (`src-tauri/src/server/spa.rs`; a test there reads the slugs from this file).
 *
 * Desktop: a section is listed once what it holds is built. The web's list, in
 * its order: models, engines, behaviour, usage, trading, chat-apps, connectors,
 * web-search, voice, move. A section that joins keeps the web's slug and place.
 */
export const CONFIG_SECTIONS = [
  {
    slug: 'models',
    title: 'Models',
    hint: 'Add models, set the default and reasoning',
    wide: true,
  },
  {
    slug: 'behaviour',
    title: 'Behaviour and limits',
    hint: 'Your instructions, reasoning, usage, spend',
    wide: false,
  },
  { slug: 'usage', title: 'Usage', hint: 'Tokens and spend by week', wide: true },
  {
    slug: 'trading',
    title: 'Trading',
    hint: 'Orders from the agent and their limits',
    wide: false,
  },
  {
    slug: 'chat-apps',
    title: 'Chat apps',
    hint: 'Telegram, WhatsApp, Slack and Discord',
    wide: false,
  },
  { slug: 'connectors', title: 'Connectors', hint: 'Tools from MCP servers', wide: false },
  { slug: 'web-search', title: 'Web search', hint: 'Search and page reading', wide: false },
  { slug: 'voice', title: 'Voice', hint: 'Talk to the agent', wide: false },
  {
    slug: 'move',
    title: 'Move your agent',
    hint: 'Export and import everything',
    wide: false,
  },
] as const

export type ConfigSection = (typeof CONFIG_SECTIONS)[number]
export type ConfigSectionSlug = ConfigSection['slug']

export function sectionPath(slug: ConfigSectionSlug): string {
  return `/agent/config/${slug}`
}

/** The section an address names; with no slug, the first. Null for a slug that is not a section. */
export function sectionAt(slug: string | undefined): ConfigSection | null {
  if (slug === undefined) return CONFIG_SECTIONS[0]
  return CONFIG_SECTIONS.find((section) => section.slug === slug) ?? null
}
