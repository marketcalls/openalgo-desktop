/**
 * Desktop: what stands where a dashboard asks for a map. OpenAlgo Desktop draws
 * none (`MAP_COMPONENTS` in `dashboardViews.ts`) and `render_ui` refuses one, so
 * this is for a view that got past the check: it says so, and ranks the places.
 */

import { dashboardComponents } from '@openuidev/dashboard-library'
import type { ComponentRenderer } from '@openuidev/react-lang'

const LEADERBOARD = dashboardComponents.find(({ name }) => name === 'Leaderboard')
const Ranking = LEADERBOARD?.component as ComponentRenderer<Record<string, unknown>> | undefined

const textsOf = (list: unknown): unknown[] => (Array.isArray(list) ? list : [])

/** Each place's name, with the kind of place a map would show by its colour. */
function places(labels: unknown, groups: unknown): string[] {
  const kinds = textsOf(groups)
  return textsOf(labels).map((label, at) => (kinds[at] ? `${label} (${kinds[at]})` : `${label}`))
}

export const MapRows: ComponentRenderer<Record<string, unknown>> = ({ props, ...rest }) => {
  const { labels, groups, values, format, previous, goodWhen, limit } = props
  const ranked = { labels: places(labels, groups), values, format, previous, goodWhen, limit }
  return (
    <>
      <p role="note" className="openui-dashboard-part-note">
        Maps are not shown in OpenAlgo Desktop.
      </p>
      {ranked.labels.length > 0 && Ranking ? <Ranking {...rest} props={ranked} /> : null}
    </>
  )
}
