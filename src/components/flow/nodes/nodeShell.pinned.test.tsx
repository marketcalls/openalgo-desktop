/**
 * The shell every node face shares (parity F-672): the root the Flow CSS
 * keys on, `workflow-node`, with the category class of the faces that have one
 * (node-start, node-trigger, node-action, node-condition, node-data,
 * node-utility) and no colour or width of its own (flowCanvas.css sets both for
 * every face), the `selected` class only while selected, how many
 * values it sets in `mono-data`, and the memo wrapper and display name each
 * face is registered with. The group box is the one face outside that shell.
 */

import { render } from '@testing-library/react'
import { type Node, ReactFlow, ReactFlowProvider } from '@xyflow/react'
import { describe, expect, it } from 'vitest'
import { nodeTypes } from './index'

/** The root element a face draws inside xyflow's node wrapper. */
function root(type: string, selected: boolean): HTMLElement {
  const node: Node = { id: `n-${type}`, type, position: { x: 0, y: 0 }, data: {}, selected }
  const { container } = render(
    <div style={{ width: 800, height: 600 }}>
      <ReactFlowProvider>
        <ReactFlow nodes={[node]} edges={[]} nodeTypes={nodeTypes} />
      </ReactFlowProvider>
    </div>
  )
  const el = container.querySelector<HTMLElement>(`.react-flow__node[data-id="${node.id}"]`)
  if (!el?.firstElementChild) throw new Error(`${type} not drawn`)
  return el.firstElementChild as HTMLElement
}

/** Every face but the group: its root classes, mono-data values and display name. */
const SHELLS: Array<[type: string, classes: string, mono: number, displayName: string]> = [
  ['start', 'workflow-node node-start', 0, 'StartNode'],
  ['priceAlert', 'workflow-node node-condition', 2, 'PriceAlertNode'],
  ['webhookTrigger', 'workflow-node node-trigger', 0, 'WebhookTriggerNode'],
  ['httpRequest', 'workflow-node', 0, 'HttpRequestNode'],
  ['orderUpdateTrigger', 'workflow-node node-trigger', 1, 'OrderUpdateTriggerNode'],
  ['placeOrder', 'workflow-node node-action', 2, 'PlaceOrderNode'],
  ['smartOrder', 'workflow-node node-action', 3, 'SmartOrderNode'],
  ['optionsOrder', 'workflow-node node-action', 2, 'OptionsOrderNode'],
  ['optionsMultiOrder', 'workflow-node node-action', 1, 'OptionsMultiOrderNode'],
  ['cancelAllOrders', 'workflow-node node-action', 0, 'CancelAllOrdersNode'],
  ['closePositions', 'workflow-node node-action', 0, 'ClosePositionsNode'],
  ['cancelOrder', 'workflow-node node-action', 1, 'CancelOrderNode'],
  ['modifyOrder', 'workflow-node node-action', 1, 'ModifyOrderNode'],
  ['basketOrder', 'workflow-node node-action', 1, 'BasketOrderNode'],
  ['splitOrder', 'workflow-node node-action', 1, 'SplitOrderNode'],
  ['positionCheck', 'workflow-node node-condition', 1, 'PositionCheckNode'],
  ['fundCheck', 'workflow-node node-condition', 1, 'FundCheckNode'],
  ['timeWindow', 'workflow-node node-condition', 2, 'TimeWindowNode'],
  ['timeCondition', 'workflow-node node-condition', 1, 'TimeConditionNode'],
  ['priceCondition', 'workflow-node node-condition', 1, 'PriceConditionNode'],
  ['varCondition', 'workflow-node node-condition', 1, 'VarConditionNode'],
  ['andGate', 'workflow-node node-condition', 0, 'AndGateNode'],
  ['orGate', 'workflow-node node-condition', 0, 'OrGateNode'],
  ['notGate', 'workflow-node node-condition', 0, 'NotGateNode'],
  ['getQuote', 'workflow-node', 1, 'GetQuoteNode'],
  ['getDepth', 'workflow-node', 1, 'GetDepthNode'],
  ['getOrderStatus', 'workflow-node', 1, 'GetOrderStatusNode'],
  ['history', 'workflow-node', 1, 'HistoryNode'],
  ['indicator', 'workflow-node', 1, 'IndicatorNode'],
  ['priorPeriodOhlc', 'workflow-node', 1, 'PriorPeriodOhlcNode'],
  ['strategyPnl', 'workflow-node', 1, 'StrategyPnlNode'],
  ['barOffset', 'workflow-node', 2, 'BarOffsetNode'],
  ['openPosition', 'workflow-node', 1, 'OpenPositionNode'],
  ['expiry', 'workflow-node', 2, 'ExpiryNode'],
  ['intervals', 'workflow-node', 0, 'IntervalsNode'],
  ['multiQuotes', 'workflow-node node-data', 1, 'MultiQuotesNode'],
  ['symbol', 'workflow-node', 1, 'SymbolNode'],
  ['optionSymbol', 'workflow-node', 2, 'OptionSymbolNode'],
  ['orderBook', 'workflow-node', 0, 'OrderBookNode'],
  ['tradeBook', 'workflow-node', 0, 'TradeBookNode'],
  ['positionBook', 'workflow-node', 0, 'PositionBookNode'],
  ['syntheticFuture', 'workflow-node', 2, 'SyntheticFutureNode'],
  ['optionChain', 'workflow-node', 2, 'OptionChainNode'],
  ['subscribeLtp', 'workflow-node', 0, 'SubscribeLTPNode'],
  ['subscribeQuote', 'workflow-node', 0, 'SubscribeQuoteNode'],
  ['subscribeDepth', 'workflow-node', 0, 'SubscribeDepthNode'],
  ['unsubscribe', 'workflow-node', 1, 'UnsubscribeNode'],
  ['holdings', 'workflow-node', 0, 'HoldingsNode'],
  ['funds', 'workflow-node', 0, 'FundsNode'],
  ['margin', 'workflow-node', 1, 'MarginNode'],
  ['telegramAlert', 'workflow-node', 0, 'TelegramAlertNode'],
  ['whatsappAlert', 'workflow-node', 0, 'WhatsappAlertNode'],
  ['slackAlert', 'workflow-node', 0, 'SlackAlertNode'],
  ['discordAlert', 'workflow-node', 0, 'DiscordAlertNode'],
  ['delay', 'workflow-node', 1, 'DelayNode'],
  ['waitUntil', 'workflow-node node-utility', 1, 'WaitUntilNode'],
  ['variable', 'workflow-node node-utility', 2, 'VariableNode'],
  ['mathExpression', 'workflow-node', 0, 'MathExpressionNode'],
  ['log', 'workflow-node node-utility', 0, 'LogNode'],
  ['holidays', 'workflow-node', 1, 'HolidaysNode'],
  ['timings', 'workflow-node', 1, 'TimingsNode'],
  ['calendar', 'workflow-node', 1, 'CalendarNode'],
]

describe('every node face shares the workflow-node shell (F-672)', () => {
  it('lists every registered face but the group', () => {
    expect(SHELLS.map(([type]) => type).sort()).toEqual(
      Object.keys(nodeTypes)
        .filter((t) => t !== 'group')
        .sort()
    )
  })

  it.each(SHELLS)('%s draws its root as "%s"', (type, classes, mono) => {
    const el = root(type, false)
    expect(el.className).toBe(classes)
    expect(el.classList.contains('workflow-node')).toBe(true)
    expect(el.classList.contains('selected')).toBe(false)
    expect(el.querySelectorAll('.mono-data')).toHaveLength(mono)
  })

  it.each(SHELLS)('%s adds only "selected" while selected', (type, classes) => {
    expect(root(type, true).className).toBe(`${classes} selected`)
  })

  it.each(SHELLS)(
    '%s is a memo component with its own display name',
    (type, _c, _m, displayName) => {
      const face = nodeTypes[type as keyof typeof nodeTypes] as unknown as {
        $$typeof: symbol
        displayName?: string
      }
      expect(face.$$typeof).toBe(Symbol.for('react.memo'))
      expect(face.displayName).toBe(displayName)
    }
  )

  it('draws the group as a dashed box, ringed while selected', () => {
    const box =
      'min-h-[150px] min-w-[200px] rounded-md border-2 border-dashed border-line-strong bg-raised/40'
    expect(root('group', false).className).toBe(box)
    expect(root('group', true).className).toBe(`${box} outline-brand outline-2 outline-offset-2`)
  })
})
