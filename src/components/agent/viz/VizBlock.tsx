/**
 * The one place a visualization's `kind` chooses a renderer.
 *
 * Three engines draw for the agent and every one of them already ships in this
 * app, so nothing here is a fourth charting stack:
 *
 * | kind | engine | already used by |
 * | --- | --- | --- |
 * | `candles` | `openalgo-charts` | the `/charts` terminal |
 * | `plotly` | `Plot2D` / `Plot3D` | `/strategybuilder` and the option pages |
 * | `openui` | OpenUI genui-lib | new here |
 * | `instrument` | `openalgo-charts`, through `CandleViz` | as above |
 * | `live_quotes` | the shared market data feed | the trading surfaces |
 * | `live_combo` | the shared market data feed | as above |
 * | `backtest` | inline SVG, from the run's own result | new here |
 * | `bot_setup` | a card a new bot's proposal is saved from | desktop only |
 * | `setting_off` | a card that opens the page of a switch that is off | new here |
 * | `snapshot` | a card for what a read returned; the live quotes card once it goes live | new here |
 * | `data_view` | the rows of a read `show_data` chose a view for | new here |
 *
 * `instrument` is a composed card rather than a fourth engine: it draws its
 * chart by mounting `CandleViz` in its inline variant, so the number of things
 * in this app that drive a charting library is unchanged by it. The two live
 * kinds are the same idea applied to the feed: they subscribe through
 * `useMarketData`, which is the one shared `MarketDataManager` connection the
 * whole application already streams on. Neither is a second WebSocket client
 * and neither is a second poller.
 *
 * **An unknown kind renders nothing, and says nothing.** A backend that learns
 * a fourth kind must be able to ship before every browser has the client that
 * draws it, and the failure a user should see for that is a chart that is not
 * there, not an error where the answer should be. The same rule covers a
 * payload a renderer cannot read: each renderer parses its own spec and
 * reports its own "nothing to draw", so there is exactly one parser per kind
 * and no second copy here to drift from it.
 *
 * Adding a renderer is a `kind` and a branch. That is the whole contract.
 */

import { lazy, type ReactNode, Suspense, useMemo } from 'react'
import { BACKTEST_VIZ } from '@/lib/agent/backtestCard'
import { DATA_VIEW_VIZ } from '@/lib/agent/dataView'
import { BOT_SETUP_VIZ } from '@/lib/agent/setupProposal'
import { ViewHostContext } from '@/lib/agent/viewHost'
import type { AgentVizItem } from '@/lib/agent/viz'
import { OPENUI_VIZ, openUiMarkup, openUiPages, openUiState, openUiView } from '@/lib/agent/viz'
import { BacktestCard } from './BacktestCard'
import { CandleViz } from './CandleViz'
import { CONNECTOR_SIGN_IN_VIZ, ConnectorSignInCard } from './ConnectorSignInCard'
import { DataViewCard } from './DataViewCard'
import { InstrumentCard } from './InstrumentCard'
import { LiveComboCard } from './LiveComboCard'
import { LiveQuotesCard } from './LiveQuotesCard'
import { PayoffCard } from './PayoffCard'
import { PlotlyViz } from './PlotlyViz'
import { SavableCard } from './SavableCard'
import { SETTING_OFF_VIZ, SettingOffCard } from './SettingOffCard'
import { SetupProposalCard } from './SetupProposalCard'
import { SnapshotCard } from './snapshot/SnapshotCard'

/**
 * The component libraries a view is drawn with, and the parts a card of 1.0.16
 * or earlier is, each fetched only once a turn holds one: most conversations
 * never do. The chart library is a chunk of its own again, which only a card
 * with a chart asks for.
 *
 * The fallback is deliberately empty. A spinner where a figure is about to
 * appear reads as a slower answer, and the chunk is served from the same origin
 * as the page that asked for it.
 */
const OpenUiViz = lazy(async () => ({ default: (await import('./OpenUiViz')).OpenUiViz }))
const StoredCardViz = lazy(async () => ({
  default: (await import('./StoredCardViz')).StoredCardViz,
}))

export interface VizBlockProps {
  /**
   * The item, straight from `AgentMessage.viz`.
   *
   * Pass the stored object rather than a fresh literal: `spec` identity is
   * what decides whether a chart is rebuilt, so a new object per render would
   * tear the chart down and build it again on every streamed token.
   */
  item: AgentVizItem
  /**
   * True while the turn is still streaming into this message. Only the OpenUI
   * block cares: a `viz` frame arrives complete, while OpenUI markup is
   * written a piece at a time and the renderer holds back the unresolved tail.
   */
  streaming?: boolean
  /** The chat the block is in, for a card that reads again. Null until it is saved. */
  conversationId?: number | null
  /** Extra classes on the block, for a host that needs to adjust margins. */
  className?: string
}

/**
 * Draw one visualization, or nothing.
 *
 * @param item - The visualization to draw.
 * @param streaming - Whether the turn is still writing into it.
 * @param conversationId - The chat the block is in.
 * @param className - Extra classes on the block.
 */
export function VizBlock({ item, streaming, conversationId, className }: VizBlockProps) {
  const host = useMemo(
    () => (conversationId === undefined ? null : { conversationId }),
    [conversationId]
  )
  if (item.kind === SETTING_OFF_VIZ)
    return <SettingOffCard spec={item.spec} className={className} />
  if (item.kind === CONNECTOR_SIGN_IN_VIZ)
    return <ConnectorSignInCard spec={item.spec} className={className} />
  if (item.kind === BOT_SETUP_VIZ)
    return <SetupProposalCard spec={item.spec} className={className} />
  const drawn = drawCard(item, streaming, className)
  if (drawn === null) return null
  const card = (
    <SavableCard name={item.title || item.kind} writing={streaming}>
      {drawn}
    </SavableCard>
  )
  return host ? <ViewHostContext.Provider value={host}>{card}</ViewHostContext.Provider> : card
}

function drawCard(item: AgentVizItem, writing?: boolean, className?: string): ReactNode {
  switch (item.kind) {
    case 'candles':
      return (
        <CandleViz spec={item.spec} title={item.title} source={item.source} className={className} />
      )
    case 'plotly':
      return (
        <PlotlyViz spec={item.spec} title={item.title} source={item.source} className={className} />
      )
    case 'instrument':
      return (
        <InstrumentCard
          spec={item.spec}
          title={item.title}
          source={item.source}
          className={className}
        />
      )
    case 'live_quotes':
      return (
        <LiveQuotesCard
          spec={item.spec}
          title={item.title}
          source={item.source}
          className={className}
        />
      )
    case 'live_combo':
      return (
        <LiveComboCard
          spec={item.spec}
          title={item.title}
          source={item.source}
          className={className}
        />
      )
    case 'snapshot':
      return (
        <SnapshotCard
          spec={item.spec}
          title={item.title}
          source={item.source}
          className={className}
        />
      )
    case DATA_VIEW_VIZ:
      return (
        <DataViewCard
          spec={item.spec}
          title={item.title}
          source={item.source}
          className={className}
        />
      )
    case BACKTEST_VIZ:
      return <BacktestCard spec={item.spec} title={item.title} className={className} />
    case 'payoff':
      // The card computes the curve with strategyMath and draws it with the
      // /strategybuilder chart, so nothing about the payoff lives here.
      return <PayoffCard spec={item.spec} title={item.title} />
    case OPENUI_VIZ:
      return (
        <Suspense fallback={null}>
          {openUiView(item.spec) ? (
            <OpenUiViz
              markup={openUiMarkup(item.spec)}
              view={openUiView(item.spec)}
              state={openUiState(item.spec)}
              pages={openUiPages(item.spec)}
              writing={writing}
              className={className}
            />
          ) : (
            <StoredCardViz markup={openUiMarkup(item.spec)} className={className} />
          )}
        </Suspense>
      )
    default:
      return null
  }
}
