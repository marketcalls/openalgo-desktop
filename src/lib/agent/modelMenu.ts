import type { AgentModel, CatalogAi } from '@/api/agent'
import { modelProviders, RAIL_SECTIONS, type RailSection } from '@/lib/agent/modelProviders'

/** How many of an AI's models show before "Show all". */
export const SUGGESTED = 4

/** Past this many models an AI's list grows a search box. */
export const SEARCH_ABOVE = 8

/** One model the menu offers: a row the trader already has, or one its AI lists. */
export interface MenuModel {
  /** Unique across AIs: the AI's key and the row's id, or the model's stored name until it has a row. */
  key: string
  aiKey: string
  name: string
  label: string
  reasoning: boolean
  /** The model row that stores it; null until it is first picked. */
  row: AgentModel | null
}

/** One connected provider, with every model it offers. */
export interface MenuAi {
  key: string
  title: string
  section: RailSection
  defaultName: string | null
  models: MenuModel[]
}

function rowLabel(row: AgentModel): string {
  return row.display_name || row.model_name
}

function fromRow(aiKey: string, row: AgentModel): MenuModel {
  return {
    key: `${aiKey}\nrow:${row.id}`,
    aiKey,
    name: row.model_name,
    label: rowLabel(row),
    reasoning: row.supports_reasoning,
    row,
  }
}

/**
 * Every AI the menu offers, in rail order: the trader's enabled rows grouped by
 * the AI they run on, joined by each connected AI's full list once the catalog
 * answers. Until it does, or if it fails, the rows alone are offered.
 */
export function menuAis(rows: AgentModel[], catalog: CatalogAi[] | undefined): MenuAi[] {
  const enabled = rows.filter((row) => row.enabled)
  const byId = new Map(enabled.map((row) => [row.id, row]))
  const known = new Set(rows.map((row) => row.id))
  const ais = new Map<string, MenuAi>()
  for (const provider of modelProviders(enabled)) {
    ais.set(provider.key, {
      key: provider.key,
      title: provider.title,
      section: provider.section,
      defaultName: null,
      models: provider.models.map((row) => fromRow(provider.key, row)),
    })
  }
  for (const ai of catalog ?? []) {
    const models: MenuModel[] = ai.models.flatMap((model) => {
      if (model.row_id !== null && known.has(model.row_id)) {
        const row = byId.get(model.row_id)
        return row ? [fromRow(ai.key, row)] : []
      }
      return [
        {
          key: `${ai.key}\n${model.name}`,
          aiKey: ai.key,
          name: model.name,
          label: model.label,
          reasoning: model.reasoning,
          row: null,
        },
      ]
    })
    const listed = new Set(models.map((model) => model.row?.id))
    const unlisted = (ais.get(ai.key)?.models ?? []).filter(
      (model) => model.row && !listed.has(model.row.id)
    )
    ais.set(ai.key, {
      key: ai.key,
      title: ai.title,
      section: ai.section,
      defaultName: ai.default,
      models: [...models, ...unlisted],
    })
  }
  const order = RAIL_SECTIONS.map((entry) => entry.section)
  return [...ais.values()].sort((a, b) => order.indexOf(a.section) - order.indexOf(b.section))
}

/** The models in the order the menu suggests them: the trader's own first, then the AI's default, then the rest. */
export function orderedModels(ai: MenuAi): MenuModel[] {
  const rank = (model: MenuModel) => {
    if (model.row) return 0
    return model.name === ai.defaultName ? 1 : 2
  }
  return ai.models
    .map((model, index) => ({ model, index }))
    .sort((a, b) => rank(a.model) - rank(b.model) || a.index - b.index)
    .map(({ model }) => model)
}

export interface ModelListing {
  shown: MenuModel[]
  /** How many models "Show all" would add; 0 when nothing is folded away. */
  hidden: number
  total: number
  /** How many match a typed search; null with no search. */
  matches: number | null
}

/**
 * What an AI's model list shows: four suggestions and the model in use, the
 * rest behind "Show all" when more than one is folded away, or every match of
 * a search.
 */
export function modelListing(
  ai: MenuAi,
  query: string,
  expanded: boolean,
  currentKey: string | null
): ModelListing {
  const ordered = orderedModels(ai)
  const total = ordered.length
  const needle = query.trim().toLowerCase()
  if (needle) {
    const shown = ordered.filter((model) =>
      `${model.label} ${model.name}`.toLowerCase().includes(needle)
    )
    return { shown, hidden: 0, total, matches: shown.length }
  }
  if (expanded) return { shown: ordered, hidden: 0, total, matches: null }
  const suggested = ordered.filter((model, index) => index < SUGGESTED || model.key === currentKey)
  const hidden = total - suggested.length
  if (hidden <= 1) return { shown: ordered, hidden: 0, total, matches: null }
  return { shown: suggested, hidden, total, matches: null }
}

/** The menu model a row is, and the AI it runs on; nulls when no AI lists it. */
export function findRow(
  ais: MenuAi[],
  rowId: number | null
): { ai: MenuAi | null; model: MenuModel | null } {
  if (rowId === null) return { ai: null, model: null }
  for (const ai of ais) {
    const model = ai.models.find((entry) => entry.row?.id === rowId)
    if (model) return { ai, model }
  }
  return { ai: null, model: null }
}
