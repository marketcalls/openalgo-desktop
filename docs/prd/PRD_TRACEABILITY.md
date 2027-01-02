# Requirements and the scenarios that cover them

One row for each requirement of the pages in this folder. "Tested" counts the
scenarios that name an automated test; the others are tagged
`@no-automated-test` in the feature file and are checked by hand.

## [OpenAlgo Desktop: Product Requirements](PRD.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-CORE-01 | `src-tauri/tests/it/api_v1_contract.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-02 | `src-tauri/tests/it/api_v1_inventory.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-03 | `src-tauri/tests/it/feed_conformance.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-04 | `src-tauri/tests/it/mcp_contract.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-05 | `src-tauri/src/config.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-06 | `src-tauri/src/error.rs` | [core_contract](../bdd/core_contract.feature) | 2 of 2 |
| FR-CORE-07 | `src-tauri/src/cache.rs` | [core_contract](../bdd/core_contract.feature) | 2 of 2 |
| FR-CORE-08 | `src-tauri/tests/it/soak.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-09 | `src-tauri/tests/it/perf/tick_to_risk.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-10 | `src-tauri/tests/it/perf/reconnect.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-11 | `src-tauri/tests/it/perf/sqlite_wait.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-12 | `src-tauri/tests/it/perf/event_burst.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |
| FR-CORE-13 | `src-tauri/tests/it/perf/disk_growth.rs` | [core_contract](../bdd/core_contract.feature) | 1 of 1 |

## [Books, funds, margin and P&L](account.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-ACC-01 | `src-tauri/src/services/account_service.rs` | [account](../bdd/account.feature) | 2 of 2 |
| FR-ACC-02 | `src-tauri/src/services/account_service.rs` | [account](../bdd/account.feature) | 2 of 2 |
| FR-ACC-03 | `src-tauri/src/services/account_service.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-04 | `src-tauri/src/services/account_service.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-05 | `src-tauri/src/services/account_service.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-06 | `src-tauri/src/brokers/types.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-07 | `src-tauri/src/services/account_service.rs` | [account](../bdd/account.feature) | 2 of 2 |
| FR-ACC-08 | `src-tauri/src/services/market_data_service.rs` | [account](../bdd/account.feature) | 2 of 2 |
| FR-ACC-09 | `src-tauri/src/services/charges_service.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-10 | `src/hooks/useOrderEventRefresh.ts` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-11 | `src/hooks/useLivePrice.ts` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-12 | `src/pages/OrderBook.tsx` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-13 | `src/pages/Positions.tsx` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-14 | `src/pages/OrderBook.tsx` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-15 | `src/pages/OrderBook.tsx` | [account](../bdd/account.feature) | 1 of 2 |
| FR-ACC-16 | `src-tauri/src/services/pnl_tracker_service.rs` | [account](../bdd/account.feature) | 2 of 2 |
| FR-ACC-17 | `src-tauri/src/services/pnl_tracker_service.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-18 | `src-tauri/src/services/pnl_capital.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-19 | `src/lib/utils.ts` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-20 | `src/hooks/useRequestGeneration.ts` | [account](../bdd/account.feature), [gtt_orders](../bdd/gtt_orders.feature) | 3 of 3 |
| FR-ACC-21 | `src-tauri/src/services/position_strategies_service.rs` | [account](../bdd/account.feature) | 4 of 4 |
| FR-ACC-22 | `src/components/books-a/useCloseQuestion.ts` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-23 | `src-tauri/src/services/ui_order_service.rs` | [account](../bdd/account.feature), [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-ACC-24 | `src-tauri/src/strategy/book/mod.rs` | [account](../bdd/account.feature) | 7 of 7 |
| FR-ACC-25 | `src-tauri/src/strategy/book/undecided.rs` | [account](../bdd/account.feature) | 1 of 1 |
| FR-ACC-26 | `src-tauri/src/services/running_positions.rs` | [account](../bdd/account.feature) | 8 of 8 |
| FR-ACC-27 | `src-tauri/src/strategy/book/products.rs`, `src-tauri/src/services/running_positions.rs` | [account](../bdd/account.feature) | 2 of 2 |
| FR-ACC-28 | `src-tauri/src/services/order_strategies_service.rs`, `src/components/books-b/useOrderStrategies.ts` | [account](../bdd/account.feature) | 4 of 4 |
| FR-ACC-29 | `src-tauri/src/services/order_service/close_all.rs` | [account](../bdd/account.feature) | 3 of 3 |

## [The Agent, the chart Assistant and MCP](agent-and-mcp.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-AI-01 | `src-tauri/src/agent/models/store/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-02 | `src-tauri/src/agent/providers/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-03 | `src-tauri/src/agent/models/secrets.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-04 | `src-tauri/src/agent/chatgpt/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-05 | `src-tauri/src/agent/providers/egress.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-06 | `src-tauri/src/agent/run/registry.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-07 | `src-tauri/src/agent/conversations/store.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-08 | `src-tauri/src/agent/run/usage.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-09 | `src/components/agent/Message.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-10 | `src-tauri/src/agent/settings/schema.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-11 | `src-tauri/src/agent/tools/orders/mod.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-12 | `src-tauri/src/agent/safety/approval.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-13 | `src/components/agent/OrderApproval.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-14 | `src-tauri/src/agent/safety/risk/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-15 | `src-tauri/src/agent/safety/risk/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-16 | `src-tauri/src/agent/tools/orders/smart.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-17 | `src-tauri/src/agent/tools/orders/smart.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-18 | `src-tauri/src/agent/tools/orders/pipeline.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-19 | `src-tauri/src/agent/safety/counters.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-20 | `src-tauri/src/agent/safety/kill_switch.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-21 | `src-tauri/src/agent/tools/orders/pipeline.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-22 | `src-tauri/src/agent/safety/audit/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-23 | `src-tauri/src/agent/tools/flow_gen.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-24 | `src-tauri/src/agent/tools/openscript_gen.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-25 | `src-tauri/src/agent/chart_contract.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-26 | `src-tauri/src/agent/websearch/taint.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-27 | `src-tauri/src/agent/websearch/fetch_url.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-28 | `src-tauri/src/agent/tools/websearch/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-29 | `src-tauri/src/agent/tools/websearch/budget.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-30 | `src-tauri/src/agent/voice/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-31 | `src-tauri/src/agent/voice/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-32 | `src-tauri/src/agent/voice/approval.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-33 | `src-tauri/src/mcp/catalog/mod.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-34 | `src-tauri/src/mcp/store.rs` | [mcp](../bdd/mcp.feature) | 3 of 3 |
| FR-AI-35 | `src-tauri/src/mcp/http.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-36 | `src-tauri/src/mcp/dispatch.rs` | [mcp](../bdd/mcp.feature) | 2 of 2 |
| FR-AI-37 | `src-tauri/src/mcp/http.rs` | [mcp](../bdd/mcp.feature) | 2 of 2 |
| FR-AI-38 | `src-tauri/src/mcp/store.rs` | [mcp](../bdd/mcp.feature) | 2 of 2 |
| FR-AI-39 | `src-tauri/src/mcp/admin.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-40 | `src-tauri/src/mcp/research/limits.rs` | [mcp](../bdd/mcp.feature) | 2 of 2 |
| FR-AI-41 | `src-tauri/src/mcp/store.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-42 | `src-tauri/src/mcp/stdio.rs` | [mcp](../bdd/mcp.feature) | 3 of 3 |
| FR-AI-43 | `src-tauri/src/mcp/envelope.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-44 | `src-tauri/src/mcp/http.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-45 | `src-tauri/src/mcp/http.rs` | [mcp](../bdd/mcp.feature) | 1 of 1 |
| FR-AI-46 | `src-tauri/src/agent/websearch/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-60 | `src/pages/agent/AgentChat.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-61 | `src-tauri/src/agent/chat/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-62 | `src-tauri/src/session/web.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-63 | `src/components/agent/ConversationSidebar.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-64 | `src-tauri/src/agent/events.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-65 | `src-tauri/src/agent/usage/ledger.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-66 | `src-tauri/src/agent/usage/spend_cap.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-67 | `src/components/agent/Composer.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-68 | `src/lib/agent/timeStamps.ts` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-69 | `src-tauri/src/agent/conversations/search.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-70 | `src/lib/agent/useChatModel.ts` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-71 | `src-tauri/src/agent/chatgpt/signin.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-72 | `src-tauri/src/agent/chatgpt/custody.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-73 | `src-tauri/src/agent/chatgpt/transfer.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-74 | `src-tauri/src/agent/mcp/adding.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-75 | `src-tauri/src/agent/mcp/registry.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-76 | `src-tauri/src/agent/mcp/address.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-77 | `src-tauri/src/agent/mcp/client.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-78 | `src-tauri/src/agent/models/service.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-79 | `src-tauri/src/agent/resolver/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-80 | `src-tauri/src/agent/models/key_server.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-81 | `src-tauri/src/agent/models/probe.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-82 | `src/components/agent/config/sections.ts` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-83 | `src/components/agent/config/UsagePanel.tsx` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-84 | `src-tauri/src/agent/run/turn.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-85 | `src-tauri/src/agent/mcp/permissions.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-86 | `src-tauri/src/agent/mcp/permissions.rs` | [agent](../bdd/agent.feature) | 5 of 5 |
| FR-AI-87 | `src-tauri/src/agent/tools/mcp/action.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-88 | `src-tauri/src/agent/mcp/client.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-89 | `src-tauri/src/agent/mcp/oauth/flow.rs` | [agent](../bdd/agent.feature) | 8 of 8 |
| FR-AI-90 | `src-tauri/src/agent/mcp/oauth/tokens.rs` | [agent](../bdd/agent.feature) | 6 of 6 |
| FR-AI-91 | `src-tauri/src/agent/media/` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-92 | `src-tauri/src/agent/media/store.rs`, `src-tauri/src/server/routes/agent/media.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-93 | `src-tauri/src/agent/tools/mcp/query.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-94 | `src-tauri/src/agent/views/connector.rs`, `src-tauri/src/agent/openui/connectors.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-100 | `src-tauri/src/agent/chat/build.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-101 | `src-tauri/src/agent/bots/store.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-102 | `src-tauri/src/agent/chat/build.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-103 | `src-tauri/src/services/sandbox_only.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-104 | `src-tauri/src/agent/chat/build.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-105 | `src-tauri/src/agent/bots/service.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-106 | `src-tauri/src/agent/bots/history.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-107 | `src/components/agent/ConversationSidebar.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-108 | `src/components/agent/bot-panel/BotSidePanel.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-109 | `src/components/trading/AgentPanel.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-110 | `src-tauri/src/agent/bots/memory/service.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-111 | `src-tauri/src/agent/bots/memory/notes.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-112 | `src-tauri/src/agent/bots/memory/text.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-113 | `src-tauri/src/agent/bots/lasting.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-114 | `src-tauri/src/agent/bots/learned_skills/service.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-115 | `src-tauri/src/agent/bots/kept.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-116 | `src-tauri/src/agent/skills/service.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-117 | `src-tauri/src/agent/skills/uploads.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-118 | `src-tauri/src/agent/bots/journal/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-119 | `src-tauri/src/agent/bots/notice/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-120 | `src-tauri/src/agent/bots/notice/words.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-121 | `src-tauri/src/agent/bots/levels/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-122 | `src-tauri/src/agent/run/calls.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-123 | `src-tauri/src/agent/bots/memory/search.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-130 | `src-tauri/src/agent/tools/near_month.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-131 | `src-tauri/src/agent/tools/trading_sessions.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-132 | `src-tauri/src/agent/tools/price_reference.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-133 | `src-tauri/src/agent/tools/snapshot_cards.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-134 | `src-tauri/src/agent/contract/viz.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-135 | `src-tauri/src/agent/views/registry.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-136 | `src/components/agent/viz/snapshot/SnapshotCard.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-137 | `src/components/agent/viz/snapshot/AccountCards.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-138 | `src-tauri/src/agent/switches.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-139 | `src-tauri/src/commands/save_card.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-140 | `src-tauri/src/agent/tools/show_data.rs` | [agent](../bdd/agent.feature) | 5 of 5 |
| FR-AI-141 | `src-tauri/src/agent/data/shapes/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-142 | `src/components/agent/viz/DataViewCard.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-143 | `src-tauri/src/agent/views/registry.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-144 | `src-tauri/src/services/options_service/chain_answer.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-145 | `src/components/agent/viz/StoredCardViz.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-146 | `src/components/agent/viz/DataViewCard.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-147 | `src-tauri/src/agent/openui/check.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-148 | `src-tauri/src/agent/views/registry.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-149 | `src/lib/agent/viewActions.ts` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-150 | `src/lib/agent/viewGuard.ts` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-151 | `src/lib/agent/writtenFigures.ts` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-152 | `src-tauri/src/agent/openui/web_pages.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-153 | `src-tauri/src/agent/views/state.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-154 | `src-tauri/src/agent/run/recorder.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-155 | `src-tauri/src/agent/openui/budget.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-156 | `vite/viewLanguage.ts` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-157 | `src-tauri/src/agent/openui/library.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-158 | `src-tauri/src/agent/views/read.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-159 | `src/lib/agent/viewActions.ts` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-160 | `src-tauri/src/agent/follow_ups/mod.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-161 | `src-tauri/src/agent/follow_ups/store.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-162 | `src-tauri/src/agent/follow_ups/owners.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-163 | `src-tauri/src/agent/follow_ups/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-164 | `src/components/agent/Composer.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-165 | `src-tauri/src/agent/tools/ask.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-166 | `src-tauri/src/agent/run/calls.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-167 | `src-tauri/src/agent/words/said.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-168 | `src-tauri/src/agent/reordering.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-169 | `src-tauri/src/agent/long_chats/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-170 | `src/components/agent/ContextRing.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-171 | `src-tauri/src/agent/usage/ledger.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-172 | `src-tauri/src/agent/long_chats/folds.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-173 | `src-tauri/src/agent/long_chats/store.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-174 | `src-tauri/src/agent/run/status.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-175 | `src/components/agent/ToolTimeline.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-176 | `src-tauri/src/agent/run/failures.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-177 | `src/lib/agent/failedActions.ts` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-178 | `src-tauri/src/agent/run/repeats.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-179 | `src-tauri/src/agent/quick_model/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-180 | `src-tauri/src/agent/chat/build.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-181 | `src-tauri/src/agent/tools/directory.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-182 | `src-tauri/src/agent/models/menu/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-183 | `src/components/agent/AnswerTable.tsx` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-184 | `src-tauri/src/agent/documents/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-185 | `src-tauri/src/agent/documents/archive.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-186 | `src-tauri/src/agent/attachments.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-187 | `src-tauri/src/agent/run/history.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-188 | `src-tauri/src/agent/follow_ups/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-189 | `src-tauri/src/agent/follow_ups/store.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-190 | `src-tauri/src/agent/chat/build.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-200 | `src-tauri/src/agent/unattended/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-201 | `src-tauri/src/agent/unattended/line.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-202 | `src-tauri/src/agent/bots/lasting.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-203 | `src-tauri/src/agent/unattended/ties.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-204 | `src-tauri/src/agent/inbox/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-205 | `src-tauri/src/agent/chat/approval.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-206 | `src-tauri/src/agent/inbox/answering.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-207 | `src-tauri/src/messaging/channels/needs_you.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-208 | `src-tauri/src/agent/leaving.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-209 | `src-tauri/src/agent/check_backs/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-210 | `src-tauri/src/agent/check_backs/source.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-211 | `src-tauri/src/agent/check_backs/source.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-212 | `src-tauri/src/agent/also_send/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-213 | `src-tauri/src/agent/bots/lasting.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-214 | `src-tauri/src/agent/watches/prices.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-215 | `src-tauri/src/agent/watches/follower.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-216 | `src-tauri/src/agent/watches/orders.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-217 | `src-tauri/src/agent/watches/orders.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-218 | `src-tauri/src/agent/watches/store.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-219 | `src-tauri/src/services/lifecycle/quit.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-220 | `src-tauri/src/agent/transfer/exporter/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-221 | `src-tauri/src/agent/transfer/exporter/documents.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-222 | `src-tauri/src/agent/transfer/mask.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-223 | `src-tauri/src/agent/transfer/exporter/bot.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-224 | `src-tauri/src/agent/transfer/service.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-225 | `src-tauri/src/agent/transfer/intake.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-226 | `src-tauri/src/agent/transfer/archive.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-227 | `src-tauri/src/agent/transfer/plan/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-228 | `src-tauri/src/agent/transfer/importer.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-229 | `src-tauri/src/agent/transfer/plan/bot.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-230 | `src-tauri/src/agent/transfer/plan/connectors.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-231 | `src-tauri/src/agent/transfer/settings_policy.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-232 | `src-tauri/src/agent/transfer/plan/bot.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-233 | `src-tauri/src/agent/bots/lasting.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-240 | `src-tauri/src/agent/routines/running.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-241 | `src-tauri/src/agent/routines/running.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-242 | `src-tauri/src/agent/routines/running.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-243 | `src-tauri/src/agent/routines/limits.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-244 | `src-tauri/src/agent/routines/running.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-245 | `src-tauri/src/agent/routines/reports/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-246 | `src-tauri/src/agent/routines/reports/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-247 | `src-tauri/src/agent/routines/reports/places.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-248 | `src-tauri/src/agent/routines/service.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-249 | `src-tauri/src/agent/routines/changes.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-250 | `src-tauri/src/agent/routines/by_bot/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-251 | `src-tauri/src/agent/routines/by_bot/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-252 | `src-tauri/src/agent/routines/by_bot/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-253 | `src-tauri/src/agent/routines/happenings/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-254 | `src-tauri/src/agent/routines/happenings/origin.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-255 | `src-tauri/src/agent/routines/webhooks/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-256 | `src-tauri/src/server/routes/agent/webhook.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-257 | `src-tauri/src/agent/routines/webhooks/payload.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-258 | `src-tauri/src/agent/routines/pages/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-259 | `src-tauri/src/agent/tools/websearch/watched.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-260 | `src-tauri/src/agent/routines/pages/address.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-261 | `src-tauri/src/agent/routines/calls/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-262 | `src-tauri/src/agent/routines/at_close.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-263 | `src-tauri/src/agent/transfer/automations.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-264 | `src-tauri/src/agent/transfer/exporter/automations.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-265 | `src-tauri/src/agent/routines/by_bot/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-290 | `src-tauri/src/agent/tools/service.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-291 | `src-tauri/src/agent/tools/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-292 | `src-tauri/src/agent/tools/sdk_guide.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-293 | `src-tauri/src/agent/prompts/sections.json` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-294 | `src-tauri/src/agent/bots/kept.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-295 | `src-tauri/src/agent/websearch/prompt.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-296 | `src-tauri/src/agent/websearch/page_reader.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-297 | `src-tauri/src/agent/prompts/turn_context.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-298 | `src-tauri/src/agent/data/drawn.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-299 | `src-tauri/src/agent/data/dashboard/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-300 | `src-tauri/src/agent/mcp/apps.rs`, `src-tauri/src/agent/mcp/listing.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-301 | `src-tauri/src/agent/tools/mcp/call.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-302 | `src-tauri/src/agent/tools/mcp/page.rs`, `src/components/agent/mcpApps/McpAppCard.tsx` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-303 | `src-tauri/src/agent/apps/policy.rs`, `src-tauri/src/agent/apps/serving.rs`, `src-tauri/src/commands/frames.rs`, `src/lib/agent/mcpApps/frameHost.ts` | [agent](../bdd/agent.feature) | 5 of 5 |
| FR-AI-304 | `src-tauri/src/agent/apps/requests.rs`, `src-tauri/src/agent/apps/approvals.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-305 | `src-tauri/src/agent/apps/link.rs`, `src/components/agent/mcpApps/McpAppCard.tsx`, `src/components/agent/mcpApps/useViewQuestions.ts`, `src/lib/agent/mcpApps/strayPress.ts` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-306 | `src-tauri/src/agent/apps/reach.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-307 | `src-tauri/src/agent/apps/store.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-270 | `src-tauri/src/agent/chat_apps/codes.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-271 | `src-tauri/src/agent/chat_apps/commands.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-272 | `src-tauri/src/agent/chat_apps/bridge/mod.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-273 | `src-tauri/src/agent/chat_apps/store.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-274 | `src-tauri/src/agent/chat_apps/bridge/mod.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-275 | `src-tauri/src/agent/chat_apps/commands.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-276 | `src-tauri/src/agent/chat_apps/through.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-277 | `src-tauri/src/agent/chat_apps/bridge/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-278 | `src-tauri/src/agent/chat_apps/messenger.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-279 | `src-tauri/src/agent/chat_apps/card.rs` | [agent](../bdd/agent.feature) | 6 of 6 |
| FR-AI-280 | `src-tauri/src/agent/chat_apps/held.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-281 | `src-tauri/src/agent/chat/approval.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-282 | `src-tauri/src/agent/chat_apps/questions.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-283 | `src-tauri/src/agent/chat_apps/whatsapp.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-284 | `src-tauri/src/agent/chat_apps/connect/saved.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-285 | `src-tauri/src/agent/chat_apps/connect/connection.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-286 | `src-tauri/src/agent/chat_apps/connect/arriving.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-287 | `src-tauri/src/agent/chat_apps/discord/arriving.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-288 | `src-tauri/src/agent/data/text.rs` | [agent](../bdd/agent.feature) | 7 of 7 |
| FR-AI-289 | `src-tauri/src/agent/usage/text.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-315 | `src/lib/agent/userBubble.ts` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-316 | `src/components/agent/SidebarTopRow.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-317 | `src/pages/agent/AgentChat.tsx` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-318 | `src-tauri/src/agent/conversations/store/beside_chart.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-319 | `src-tauri/src/agent/chat/build.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-320 | `src-tauri/src/agent/bots/setup/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-321 | `src-tauri/src/agent/bots/setup/service.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-322 | `src-tauri/src/agent/bots/setup/proposal.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-330 | `src-tauri/src/agent/redact/named.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-331 | `src-tauri/src/agent/conversations/store.rs`, `src/lib/agent/followUp.ts` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-332 | `src-tauri/src/agent/unattended/ties.rs`, `src-tauri/src/agent/inbox/mod.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-340 | `src-tauri/src/agent/routines/checks.rs`, `src/components/agent/automations/TradesAlone.tsx`, `src/components/agent/automations/TradesAloneDialog.tsx` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-341 | `src-tauri/src/agent/routines/alone.rs`, `src-tauri/src/agent/run/unasked.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-342 | `src-tauri/src/agent/routines/alone.rs`, `src-tauri/src/agent/tools/orders/unasked.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-343 | `src-tauri/src/agent/routines/alone.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-344 | `src-tauri/src/agent/routines/store/orders.rs`, `src-tauri/src/agent/routines/reports/reading.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-345 | `src-tauri/src/agent/routines/checks.rs`, `src-tauri/src/agent/reordering.rs` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-346 | `src-tauri/src/db/sqlite/monitor/ai_client_lines.rs`, `src-tauri/src/db/sqlite/monitor/ai_client_lines/rebuild.rs` | [agent](../bdd/agent.feature) | 4 of 4 |
| FR-AI-347 | `src-tauri/src/agent/routines/script/mod.rs`, `src/components/agent/automations/CodeFields.tsx` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-348 | `src-tauri/src/agent/routines/script/mod.rs`, `src-tauri/src/agent/routines/store/scripts.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-349 | `src/components/agent/automations/ReadCodeDialog.tsx`, `src/components/agent/WholeCode.tsx`, `src/lib/agent/automationRequests.ts` | [agent](../bdd/agent.feature) | 3 of 3 |
| FR-AI-350 | `src-tauri/src/agent/routines/by_bot/mod.rs`, `src-tauri/src/agent/tools/routines/code.rs` | [agent](../bdd/agent.feature) | 1 of 1 |
| FR-AI-351 | `src-tauri/src/agent/routines/script/run.rs`, `src-tauri/src/agent/routines/script/found.rs`, `src-tauri/src/agent/unattended/line.rs` | [agent](../bdd/agent.feature) | 2 of 2 |
| FR-AI-352 | `src/lib/agent/approvalCards.ts`, `src-tauri/src/agent/tools/spec_contract.rs` | [agent](../bdd/agent.feature) | 1 of 1 |

## [The app's lifecycle, health and logs](app-lifecycle.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-APP-01 | `.github/workflows/install-smoke.yml` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-02 | `src-tauri/src/config.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-03 | `src-tauri/src/server/mod.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 3 of 3 |
| FR-APP-04 | `src-tauri/src/server/routes/settings.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-05 | `src-tauri/src/server/routes/settings.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-06 | `src/pages/settings/ServerSettings.tsx` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-07 | `src/components/desktop/ServerStatusCard.tsx` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-08 | `src-tauri/src/services/lifecycle/quit.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 3 of 3 |
| FR-APP-09 | `src-tauri/src/services/lifecycle/quit.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-10 | `src-tauri/src/startup.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-11 | `src-tauri/src/services/lifecycle/wake.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-12 | `src-tauri/src/services/lifecycle/wake.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-13 | `src-tauri/src/db/upgrade.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-14 | `src-tauri/src/security/fsperm.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-15 | `src-tauri/src/db/upgrade.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-16 | `src-tauri/src/db/upgrade.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-17 | `src-tauri/src/db/upgrade.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-18 | `src-tauri/src/db/upgrade.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-19 | `src-tauri/src/services/update/service.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-20 | `src-tauri/src/updater.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-21 | `src-tauri/src/services/update/release.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-22 | `src-tauri/src/services/update/service.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-23 | `src-tauri/src/services/update/release.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-24 | `src-tauri/src/server/routes/update.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-25 | `src-tauri/src/services/health_service.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 2 of 2 |
| FR-APP-26 | `src-tauri/src/services/health_service.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 2 of 2 |
| FR-APP-27 | `src/pages/HealthMonitor.tsx` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 4 of 4 |
| FR-APP-28 | `src/components/desktop/health/AppHealthCards.tsx` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 1 of 1 |
| FR-APP-29 | `src-tauri/src/server/routes/admin.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 3 of 3 |
| FR-APP-30 | `src-tauri/src/services/monitor.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 2 of 2 |
| FR-APP-31 | `src-tauri/src/services/latency_service.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 2 of 2 |
| FR-APP-32 | `src-tauri/src/services/error_log.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 4 of 4 |
| FR-APP-33 | `src-tauri/src/db/sqlite/monitor/mod.rs` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 2 of 2 |
| FR-APP-34 | `src/config/navigation.ts` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 3 of 3 |
| FR-APP-37 | `src/components/layout/AppChrome.tsx` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 1 of 1 |
| FR-APP-38 | `src/components/layout/AppChrome.tsx` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 1 of 1 |
| FR-APP-39 | `src/lib/scrollbars.ts` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 1 of 1 |
| FR-APP-35 | `src/stores/themeStore.ts` | [monitoring_and_health](../bdd/monitoring_and_health.feature) | 1 of 1 |
| FR-APP-36 | `src-tauri/tauri.conf.json` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |
| FR-APP-40 | `src-tauri/src/commands/downloads.rs` | [app_lifecycle](../bdd/app_lifecycle.feature) | 2 of 2 |
| FR-APP-41 | `src/app/providers.tsx` | [app_lifecycle](../bdd/app_lifecycle.feature) | 1 of 1 |

## [Brokers and their sessions](brokers.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-BRK-01 | `src-tauri/src/brokers/catalog.rs` | [broker_inventory](../bdd/broker_inventory.feature) | 2 of 2 |
| FR-BRK-02 | `src-tauri/src/services/broker_config_service.rs` | [broker_inventory](../bdd/broker_inventory.feature) | 2 of 2 |
| FR-BRK-03 | `src-tauri/src/services/broker_config_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-04 | `src-tauri/src/services/broker_config_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-05 | `src-tauri/src/services/broker_config_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-06 | `src-tauri/src/brokers/setup_guide.rs` | [broker_inventory](../bdd/broker_inventory.feature) | 1 of 1 |
| FR-BRK-07 | `src-tauri/src/services/broker_config_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 3 of 3 |
| FR-BRK-08 | `src-tauri/src/services/broker_config_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-09 | `src-tauri/src/services/broker_auth_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-10 | `src-tauri/src/db/sqlite/oauth_state.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-11 | `src-tauri/src/services/broker_auth_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-12 | `src-tauri/src/brokers/catalog.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-13 | `src-tauri/src/services/broker_auth_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-14 | `src/pages/BrokerSelect.tsx` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-15 | `src-tauri/src/services/broker_auth_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-16 | `src-tauri/src/services/broker_auth_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-17 | `src-tauri/src/services/broker_switch.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-18 | `src-tauri/src/services/broker_switch.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-19 | `src-tauri/src/services/broker_switch.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-20 | `src-tauri/src/services/broker_switch.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-21 | `src-tauri/src/services/broker_auth_service/resume.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-22 | `src-tauri/src/session/mod.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-23 | `src-tauri/src/brokers/catalog.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-24 | `src-tauri/src/services/broker_auth_service/pending_revoke.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-25 | `src-tauri/src/services/master_contract_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-26 | `src-tauri/src/services/master_contract_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-27 | `src-tauri/src/services/master_contract_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-28 | `src-tauri/src/services/master_contract_service/cutoff_refresh.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-29 | `src-tauri/src/brokers/common/symbols.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-30 | `src-tauri/src/brokers/common/master_contract.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-31 | `src-tauri/src/brokers/common/ratelimit.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-32 | `src-tauri/src/brokers/common/ratelimit.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-33 | `src-tauri/src/brokers/fyers/ratelimit.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-34 | `src-tauri/src/services/request_budget_service.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-35 | `src-tauri/src/brokers/fyers/ratelimit.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 1 of 1 |
| FR-BRK-36 | `src-tauri/src/brokers/nubra/market_data_v2.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 2 of 2 |
| FR-BRK-37 | `src-tauri/src/brokers/nubra/history_v2.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 3 of 3 |
| FR-BRK-38 | `src-tauri/src/brokers/nubra/streaming/stream.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 4 of 4 |
| FR-BRK-39 | `src-tauri/src/brokers/nubra/streaming/mod.rs` | [broker_sessions](../bdd/broker_sessions.feature) | 3 of 3 |

## [Charting terminal](charting-terminal.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-CHT-01 | `src/pages/Trading.tsx` | [charting_terminal](../bdd/charting_terminal.feature) | 0 of 2 |
| FR-CHT-02 | `src/lib/trading/terminal.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-03 | `src/lib/trading/terminal.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 2 of 2 |
| FR-CHT-04 | `src/lib/trading/terminal.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 0 of 1 |
| FR-CHT-05 | `src/lib/trading/terminal.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 2 of 2 |
| FR-CHT-06 | `src/lib/trading/semiAutoQueue.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-07 | `src/components/trading/ChartPane.tsx`, `src/components/trading/dock/useWithdrawOnSwitch.ts`, `src/lib/trading/terminal.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 4 of 4 |
| FR-CHT-08 | `src/components/trading/ChartPane.tsx` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-09 | `src/components/trading/dock/orderActions.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 2 of 2 |
| FR-CHT-10 | `src/lib/chart/layouts.tsx` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-11 | `src/lib/trading/workspaceTransition.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-12 | `src/lib/trading/timeframeFeed.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-13 | `src/lib/trading/quickEntry.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-14 | `src-tauri/src/db/sqlite/watchlist.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 2 of 2 |
| FR-CHT-15 | `src/components/trading/WatchlistPanel.tsx` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-16 | `src/lib/trading/drawTools.tsx` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-17 | `src/lib/trading/drawingScope.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-18 | `src/components/trading/ChartPane.tsx` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-19 | `src/lib/trading/timeframeFeed.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-20 | `src/lib/trading/customIndicators.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-21 | `src-tauri/src/trading/indicators.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-22 | `src/lib/trading/alertRuntime.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-23 | `src/lib/trading/alertDelivery.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-24 | `src-tauri/src/db/sqlite/alert_log.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-25 | `src/hooks/useChartSync.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-26 | `src-tauri/src/server/routes/chart_sync.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-27 | `src-tauri/src/trading/chart_sync/credentials.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-28 | `src-tauri/src/trading/chart_sync/modules/mod.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-29 | `src-tauri/src/trading/chart_sync/service/save.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-30 | `src-tauri/src/trading/chart_sync/service/save.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-31 | `src/hooks/useChartSync.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-32 | `src-tauri/src/services/chart_prefs_service.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-33 | `src/lib/trading/openscriptFiles.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-34 | `src-tauri/src/trading/scripts.rs` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-35 | `src/lib/trading/openscriptDrafts.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-36 | `src/lib/trading/backtestRun.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |
| FR-CHT-37 | `src/lib/trading/instrumentFacts.ts` | [charting_terminal](../bdd/charting_terminal.feature) | 1 of 1 |

## [Flow](flow.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-FLOW-01 | `src-tauri/src/flow/validator/catalog.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-02 | `src/pages/flow/FlowEditor.tsx` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-03 | `src-tauri/src/flow/validator/mod.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-04 | `src-tauri/src/flow/service/activation.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-05 | `src-tauri/src/flow/executor/mod.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-06 | `src-tauri/src/flow/executor/walk.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-07 | `src-tauri/src/flow/executor/walk.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-08 | `src-tauri/src/flow/executor/mod.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-09 | `src-tauri/src/flow/store/executions.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-10 | `src-tauri/src/flow/contract/node.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-11 | `src-tauri/src/flow/executor/walk.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-12 | `src-tauri/src/flow/nodes/orders.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-13 | `src-tauri/src/flow/nodes/internal.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-14 | `src-tauri/src/flow/validator/structure.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-15 | `src-tauri/src/flow/triggers/scheduler.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-16 | `src-tauri/src/flow/triggers/scheduler.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-17 | `src-tauri/src/flow/triggers/restore.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-18 | `src-tauri/src/flow/triggers/runs.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-19 | `src-tauri/src/flow/triggers/price_monitor.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-20 | `src-tauri/src/flow/triggers/price_monitor.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-21 | `src-tauri/src/flow/service/webhooks.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-22 | `src-tauri/src/flow/service/webhooks.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-23 | `src-tauri/src/flow/service/webhook_guard.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-24 | `src-tauri/src/flow/service/webhooks.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-25 | `src-tauri/src/flow/nodes/http/guard.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-26 | `src-tauri/src/flow/nodes/http/client.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-27 | `src-tauri/src/flow/nodes/http/mod.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-28 | `src-tauri/src/flow/service/transfer.rs` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-29 | `src-tauri/src/flow/service/transfer.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-30 | `src-tauri/src/flow/store/workflows.rs` | [flow](../bdd/flow.feature) | 1 of 1 |
| FR-FLOW-31 | `src/components/desktop/FlowRunNow.tsx` | [flow](../bdd/flow.feature) | 2 of 2 |
| FR-FLOW-32 | `src-tauri/src/flow/nodes/books.rs` | [flow](../bdd/flow.feature) | 1 of 1 |

## [Historify](historify.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-HIS-01 | `src-tauri/src/historify/symbol_resolution.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-02 | `src/pages/Historify.tsx` | [historify](../bdd/historify.feature) | 2 of 2 |
| FR-HIS-03 | `src-tauri/src/historify/symbol_resolution.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-04 | `src-tauri/src/historify/interval.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-05 | `src-tauri/src/historify/source.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-06 | `src-tauri/src/historify/jobs/processor.rs` | [historify](../bdd/historify.feature) | 2 of 2 |
| FR-HIS-07 | `src-tauri/src/historify/jobs/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-08 | `src-tauri/src/historify/jobs/processor.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-09 | `src-tauri/src/historify/jobs/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-10 | `src-tauri/src/historify/jobs/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-11 | `src-tauri/src/historify/jobs/processor.rs` | [historify](../bdd/historify.feature) | 2 of 2 |
| FR-HIS-12 | `src-tauri/src/historify/db/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-13 | `src-tauri/src/historify/scheduler.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-14 | `src-tauri/src/historify/scheduler.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-15 | `src-tauri/src/historify/scheduler.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-16 | `src-tauri/src/historify/scheduler.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-17 | `src-tauri/src/historify/scheduler.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-18 | `src-tauri/src/historify/scheduler.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-19 | `src-tauri/src/historify/db/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-20 | `src-tauri/src/historify/db/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-21 | `src/lib/historify/intervals.ts` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-22 | `src/lib/chart/feeds/historifyFeed.ts` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-23 | `src-tauri/src/historify/service.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-24 | `src-tauri/src/historify/export.rs` | [historify](../bdd/historify.feature) | 2 of 2 |
| FR-HIS-25 | `src-tauri/src/historify/import.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-26 | `src-tauri/src/historify/export.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-27 | `src-tauri/src/historify/import.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-28 | `src-tauri/src/db/duckdb/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-29 | `src-tauri/src/historify/jobs/processor.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-30 | `src-tauri/src/db/duckdb/recovery.rs` | [historify](../bdd/historify.feature) | 2 of 2 |
| FR-HIS-31 | `src-tauri/src/state.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-32 | `src-tauri/src/db/duckdb/recovery.rs` | [historify](../bdd/historify.feature) | 2 of 2 |
| FR-HIS-33 | `src-tauri/src/db/duckdb/migrations.rs` | [historify](../bdd/historify.feature) | 1 of 1 |
| FR-HIS-34 | `src-tauri/src/server/routes/historify/mod.rs` | [historify](../bdd/historify.feature) | 1 of 1 |

## [Symbols, prices and the WebSocket feed](market-data.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-MKT-01 | `src-tauri/src/services/master_contract_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-02 | `src-tauri/src/services/master_contract_service/cutoff_refresh.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-03 | `src-tauri/src/services/master_contract_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-04 | `src-tauri/src/services/master_contract_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-05 | `src-tauri/src/services/symbol_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-06 | `src-tauri/src/brokers/common/underlying.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-07 | `src-tauri/src/services/symbol_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-08 | `src-tauri/src/services/symbol_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-09 | `src-tauri/src/services/options_service/mod.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-10 | `src-tauri/src/services/symbol_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-11 | `src-tauri/src/services/contract_session.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-12 | `src-tauri/src/services/market_data_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-13 | `src-tauri/src/services/market_data_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-14 | `src-tauri/src/services/market_data_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-15 | `src-tauri/src/services/market_data_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-16 | `src-tauri/src/services/market_data_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-17 | `src-tauri/src/services/market_data_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-18 | `src-tauri/src/db/sqlite/market_calendar.rs` | [market_data](../bdd/market_data.feature) | 2 of 2 |
| FR-MKT-19 | `src-tauri/src/services/market_calendar_service.rs` | [market_data](../bdd/market_data.feature) | 3 of 3 |
| FR-MKT-20 | `src-tauri/src/services/market_calendar_service.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |
| FR-MKT-21 | `src-tauri/src/feed/server/mod.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 3 of 3 |
| FR-MKT-22 | `src-tauri/src/feed/server/mod.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-23 | `src-tauri/src/feed/auth.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-24 | `src-tauri/src/feed/auth.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-25 | `src-tauri/src/feed/server/mod.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-26 | `src-tauri/src/device_auth/socket.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-27 | `src-tauri/src/feed/server/session.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-28 | `src-tauri/src/feed/bridge/apply.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-29 | `src-tauri/src/feed/server/session.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-30 | `src-tauri/src/feed/refusals.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-31 | `src-tauri/src/feed/bridge.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-32 | `src-tauri/src/feed/orders.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-33 | `src-tauri/src/feed/protocol/market.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-34 | `src-tauri/src/feed/bridge/snapshot.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-35 | `src-tauri/src/feed/bridge.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-36 | `src-tauri/src/feed/registry.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-37 | `src-tauri/src/feed/bridge/snapshot.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-38 | `src/lib/MarketDataManager.ts` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-39 | `src-tauri/src/websocket/manager.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-40 | `src-tauri/src/websocket/manager.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-41 | `src/lib/MarketDataManager.ts` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-42 | `src/lib/depthFallback.ts` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-43 | `src-tauri/src/feed/outbox.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-44 | `src-tauri/src/feed/server/waiting.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-45 | `src-tauri/src/feed/server/budget.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 2 of 2 |
| FR-MKT-46 | `src-tauri/src/feed/mod.rs` | [websocket_feed](../bdd/websocket_feed.feature) | 1 of 1 |
| FR-MKT-47 | `src-tauri/src/brokers/common/history.rs` | [market_data](../bdd/market_data.feature) | 1 of 1 |

## [Messages: Telegram, WhatsApp, Slack and Discord](messaging.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-MSG-01 | `src-tauri/src/messaging/channels/categories.rs` | [messaging](../bdd/messaging.feature) | 2 of 2 |
| FR-MSG-02 | `src-tauri/src/messaging/channels/categories.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-03 | `src-tauri/src/messaging/channels/settings.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-04 | `src-tauri/src/messaging/channels/formatting.rs` | [messaging](../bdd/messaging.feature) | 2 of 2 |
| FR-MSG-05 | `src-tauri/src/messaging/channels/subscriber.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-06 | `src-tauri/src/messaging/channels/notice.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-07 | `src-tauri/src/messaging/telegram/bot.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-08 | `src-tauri/src/messaging/telegram/bot.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-09 | `src-tauri/src/messaging/telegram/bot.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-10 | `src-tauri/src/messaging/telegram/bot/closeall.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-11 | `src-tauri/src/messaging/telegram/reconnect.rs` | [messaging](../bdd/messaging.feature) | 2 of 2 |
| FR-MSG-12 | `src-tauri/src/messaging/telegram/reconnect.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-13 | `src-tauri/src/messaging/telegram/mod.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-14 | `src-tauri/src/messaging/telegram/pacing.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-15 | `src-tauri/src/messaging/whatsapp/mod.rs` | [messaging](../bdd/messaging.feature) | 2 of 2 |
| FR-MSG-16 | `src-tauri/src/messaging/whatsapp/mod.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-17 | `src-tauri/src/messaging/whatsapp/mod.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-18 | `src-tauri/src/messaging/channels/webhook/mod.rs` | [messaging](../bdd/messaging.feature) | 2 of 2 |
| FR-MSG-19 | `src-tauri/src/messaging/channels/webhook/mod.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-20 | `src-tauri/src/messaging/channels/webhook/send.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-21 | `src-tauri/src/messaging/sealed.rs` | [messaging](../bdd/messaging.feature) | 2 of 2 |
| FR-MSG-22 | `src-tauri/src/services/core.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-23 | `src-tauri/src/messaging/channels/notify.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-24 | `src/lib/trading/alertDelivery.ts` | [messaging](../bdd/messaging.feature) | 1 of 1 |
| FR-MSG-25 | `src-tauri/src/messaging/mod.rs` | [messaging](../bdd/messaging.feature) | 1 of 1 |

## [OpenScript live runs](openscript-live.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-OSC-01 | `src-tauri/src/trading/runner/deployments.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-02 | `src-tauri/src/trading/runner/launch.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-03 | `src-tauri/src/trading/runner/launch.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-04 | `src-tauri/src/trading/runner/launch.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-05 | `src-tauri/src/trading/runner/launch.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-06 | `src-tauri/src/trading/runner/elsewhere.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-07 | `src-tauri/src/services/live_owner.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-08 | `src/runner/driver.ts` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-09 | `src-tauri/src/trading/runner/repeats.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-10 | `src-tauri/src/trading/runner/reconcile.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-11 | `src-tauri/src/trading/runner/page.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-12 | `src-tauri/src/trading/runner/books.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-13 | `src-tauri/src/trading/runner/approval.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-14 | `src-tauri/src/trading/runner/orders.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-15 | `src-tauri/src/trading/runner/ending.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-16 | `src-tauri/src/trading/runner/ending.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 3 of 3 |
| FR-OSC-17 | `src-tauri/src/trading/runner/ending.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-18 | `src-tauri/src/trading/runner/ending.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-19 | `src-tauri/src/trading/runner/identity.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-20 | `src-tauri/src/trading/runner/mod.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-21 | `src-tauri/src/trading/runner/mod.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-22 | `src-tauri/src/trading/runner/embedded/limits.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-23 | `src-tauri/src/trading/runner/embedded/mod.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-24 | `src-tauri/src/trading/runner/schedule.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 2 of 2 |
| FR-OSC-25 | `src-tauri/src/trading/runner/mod.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |
| FR-OSC-26 | `src-tauri/src/trading/runner/mod.rs` | [openscript_live_runs](../bdd/openscript_live_runs.feature) | 1 of 1 |

## [Options and analysis tools](options-and-analysis-tools.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-TOOL-01 | `src/lib/tools.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 0 of 1 |
| FR-TOOL-02 | `src-tauri/src/server/routes/options_tools.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |
| FR-TOOL-03 | `src/hooks/useExpiryLookup.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |
| FR-TOOL-04 | `src-tauri/src/services/options_service/mod.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-05 | `src/hooks/useExpiryLookup.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-06 | `src/lib/serverSentence.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-07 | `src-tauri/src/services/tools_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-08 | `src-tauri/src/analytics/parity_forward.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 3 of 3 |
| FR-TOOL-09 | `src-tauri/src/services/options_service/futures.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-10 | `src-tauri/src/services/options_service/expiry_cutoff.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-11 | `src-tauri/src/services/options_service/greeks_answers.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |
| FR-TOOL-12 | `src-tauri/src/services/options_service/greeks_answers.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-13 | `src/lib/optionGreeks.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-14 | `src/hooks/useOptionChainLive.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-15 | `src/lib/putCallRatio.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-16 | `src/hooks/useOptionChainPreferences.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-17 | `src-tauri/src/services/chain_tools_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-18 | `src-tauri/src/services/chain_tools_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |
| FR-TOOL-19 | `src-tauri/src/services/chain_tools_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-20 | `src-tauri/src/services/chain_tools_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-21 | `src/lib/openInterestLots.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-22 | `src-tauri/src/services/strike_profile_service/mod.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-23 | `src-tauri/src/services/strike_profile_service/mod.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-24 | `src/components/tools/ToolModelNote.tsx` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-25 | `src-tauri/src/analytics/chain.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-26 | `src-tauri/src/services/vol_surface_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-27 | `src-tauri/src/analytics/candle_forward.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-28 | `src-tauri/src/analytics/straddle.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-29 | `src-tauri/src/analytics/straddle.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-30 | `src-tauri/src/services/sector_rotation_service/mod.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-31 | `src-tauri/src/services/sector_rotation_service/mod.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |
| FR-TOOL-32 | `src-tauri/src/services/sector_rotation_service/mod.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-33 | `src-tauri/src/services/arbitrage_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-34 | `src/pages/Arbitrage.tsx` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-35 | `src/pages/StrategyBuilder.tsx` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-36 | `src/pages/StrategyBuilder.tsx` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-37 | `src/lib/strategyContracts.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-38 | `src/components/trading/ExecuteBasketDialog.tsx` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-39 | `src/lib/strategyMath.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 1 of 1 |
| FR-TOOL-40 | `src-tauri/src/services/strategy_portfolio_service.rs` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |
| FR-TOOL-41 | `src/components/option-chain/chainFormat.ts` | [analysis_tools](../bdd/analysis_tools.feature) | 2 of 2 |

## [Orders](orders.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-ORD-01 | `src-tauri/src/services/order_router.rs` | [orders](../bdd/orders.feature) | 2 of 2 |
| FR-ORD-02 | `src-tauri/src/services/order_router.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-03 | `src-tauri/src/services/order_router.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-04 | `src-tauri/src/services/live_owner.rs` | [action_center](../bdd/action_center.feature), [orders](../bdd/orders.feature) | 2 of 2 |
| FR-ORD-05 | `src-tauri/src/services/order_service.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-06 | `src-tauri/src/services/order_service/smart.rs` | [orders](../bdd/orders.feature) | 3 of 3 |
| FR-ORD-07 | `src-tauri/src/services/order_service/smart.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-08 | `src-tauri/src/services/batch_order_service.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-09 | `src-tauri/src/services/batch_order_service.rs` | [orders](../bdd/orders.feature) | 2 of 2 |
| FR-ORD-10 | `src-tauri/src/services/options_order_service.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-11 | `src-tauri/src/services/order_service.rs` | [gtt_orders](../bdd/gtt_orders.feature), [orders](../bdd/orders.feature) | 2 of 2 |
| FR-ORD-12 | `src-tauri/src/services/order_service.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-13 | `src-tauri/src/services/order_service.rs` | [orders](../bdd/orders.feature) | 2 of 2 |
| FR-ORD-14 | `src-tauri/src/services/schemas.rs` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-15 | `src-tauri/src/services/order_service.rs` | [gtt_orders](../bdd/gtt_orders.feature), [orders](../bdd/orders.feature) | 3 of 3 |
| FR-ORD-16 | `src-tauri/src/services/order_service.rs` | [gtt_orders](../bdd/gtt_orders.feature), [orders](../bdd/orders.feature) | 4 of 4 |
| FR-ORD-17 | `src-tauri/src/brokers/common/outcome.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-18 | `src-tauri/src/services/order_service.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 2 of 2 |
| FR-ORD-19 | `src-tauri/src/brokers/common/outcome.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-20 | `src-tauri/src/services/batch_order_service.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-21 | `src-tauri/src/services/order_reconciler/mod.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 3 of 3 |
| FR-ORD-22 | `src-tauri/src/services/order_reconciler/mod.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 4 of 4 |
| FR-ORD-23 | `src-tauri/src/services/order_reconciler/mod.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-24 | `src-tauri/src/services/order_reconciler/mod.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 5 of 5 |
| FR-ORD-25 | `src-tauri/src/services/order_reconciler/held.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 5 of 5 |
| FR-ORD-26 | `src-tauri/src/services/order_reconciler/mod.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-27 | `src-tauri/src/services/order_router.rs` | [action_center](../bdd/action_center.feature) | 2 of 2 |
| FR-ORD-28 | `src-tauri/src/services/order_service.rs` | [action_center](../bdd/action_center.feature) | 1 of 1 |
| FR-ORD-29 | `src-tauri/src/services/action_center_service.rs` | [action_center](../bdd/action_center.feature) | 4 of 4 |
| FR-ORD-30 | `src/pages/ActionCenter.tsx` | [action_center](../bdd/action_center.feature) | 2 of 2 |
| FR-ORD-31 | `src-tauri/src/services/order_service.rs` | [action_center](../bdd/action_center.feature) | 1 of 1 |
| FR-ORD-32 | `src-tauri/src/services/schemas.rs` | [gtt_orders](../bdd/gtt_orders.feature) | 1 of 1 |
| FR-ORD-33 | `src-tauri/src/services/gtt_service.rs` | [gtt_orders](../bdd/gtt_orders.feature) | 3 of 3 |
| FR-ORD-34 | `src-tauri/src/services/gtt_service.rs` | [gtt_orders](../bdd/gtt_orders.feature) | 1 of 1 |
| FR-ORD-35 | `src-tauri/src/services/gtt_service.rs` | [gtt_orders](../bdd/gtt_orders.feature) | 1 of 1 |
| FR-ORD-36 | `src/components/trading/PlaceOrderDialog.tsx` | [orders](../bdd/orders.feature) | 1 of 1 |
| FR-ORD-37 | `src/lib/trading/restingStops.ts` | [orders](../bdd/orders.feature) | 4 of 4 |
| FR-ORD-38 | `src-tauri/src/server/run_to_end.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 3 of 3 |
| FR-ORD-39 | `src-tauri/src/state.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 5 of 5 |
| FR-ORD-40 | `src-tauri/src/strategy/reconcile.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-41 | `src-tauri/src/strategy/reconcile.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |
| FR-ORD-42 | `src-tauri/src/strategy/reconcile.rs`, `src-tauri/src/scalping/monitor/reconcile.rs` | [order_outcomes](../bdd/order_outcomes.feature) | 1 of 1 |

## [REST API](rest-api.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-API-01 | `src-tauri/src/server/api_v1/mod.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-02 | `src-tauri/src/server/envelope.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-03 | `src-tauri/src/server/api_v1/mod.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 2 of 2 |
| FR-API-04 | `src-tauri/src/server/api_v1/mod.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 2 of 2 |
| FR-API-05 | `src-tauri/src/server/api_v1/mod.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 2 of 2 |
| FR-API-06 | `src-tauri/src/server/api_v1/sector_rotation.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-07 | `src-tauri/src/services/apikey_service.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-08 | `src-tauri/src/services/schema.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-09 | `src-tauri/src/server/api_v1/mod.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-10 | `src-tauri/src/server/envelope.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 2 of 2 |
| FR-API-11 | `src-tauri/src/server/envelope.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-12 | `src-tauri/src/services/account_service.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-13 | `src-tauri/src/services/account_service.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-14 | `src-tauri/src/services/market_data_service.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-15 | `src-tauri/src/services/symbol_service.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-16 | `src-tauri/src/server/ratelimit/api_limits.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 2 of 2 |
| FR-API-17 | `src-tauri/src/server/ratelimit/api_limits.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-18 | `src-tauri/tests/it/api_v1_contract.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-19 | `src-tauri/tests/it/api_v1_inventory.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |
| FR-API-20 | `src-tauri/src/services/analyzer_service.rs` | [rest_api_inventory](../bdd/rest_api_inventory.feature) | 1 of 1 |

## [Sandbox mode (analyzer mode)](sandbox.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-SBX-01 | `src-tauri/src/services/order_service.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-02 | `src-tauri/src/sandbox/orders.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-03 | `src-tauri/src/sandbox/engine.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-04 | `src-tauri/src/sandbox/config.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-05 | `src-tauri/src/sandbox/config.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-06 | `src-tauri/src/sandbox/mod.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-07 | `src-tauri/src/sandbox/squareoff.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-08 | `src-tauri/src/sandbox/funds.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-09 | `src-tauri/src/sandbox/placement.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-10 | `src-tauri/src/sandbox/execution.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-11 | `src-tauri/src/sandbox/funds.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-12 | `src-tauri/src/sandbox/execution.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-13 | `src-tauri/src/sandbox/execution.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-14 | `src-tauri/src/sandbox/execution.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-15 | `src-tauri/src/sandbox/execution.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-16 | `src-tauri/src/sandbox/quotes.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-17 | `src-tauri/src/sandbox/placement.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-18 | `src-tauri/src/sandbox/engine.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-19 | `src-tauri/src/sandbox/positions.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-20 | `src-tauri/src/sandbox/placement.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-21 | `src-tauri/src/sandbox/positions.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-22 | `src-tauri/src/sandbox/charge_manager/mod.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-23 | `src-tauri/src/sandbox/charge_manager/settings.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-24 | `src-tauri/src/sandbox/charges/mod.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-25 | `src-tauri/src/sandbox/squareoff.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-26 | `src-tauri/src/sandbox/placement.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-27 | `src-tauri/src/sandbox/expiry.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-28 | `src-tauri/src/sandbox/holdings.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-29 | `src-tauri/src/sandbox/session.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-30 | `src-tauri/src/sandbox/squareoff.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-31 | `src-tauri/src/sandbox/catch_up.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-32 | `src-tauri/src/sandbox/gtt.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-33 | `src-tauri/src/sandbox/gtt/trigger.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-34 | `src-tauri/src/sandbox/gtt/trigger.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-35 | `src-tauri/src/sandbox/funds.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-36 | `src-tauri/src/sandbox/squareoff.rs` | [sandbox](../bdd/sandbox.feature) | 2 of 2 |
| FR-SBX-37 | `src-tauri/src/services/order_service.rs` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |
| FR-SBX-38 | `src/components/sandbox/SandboxModelNote.tsx` | [sandbox](../bdd/sandbox.feature) | 1 of 1 |

## [Scalping terminal](scalping.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-SCL-01 | `src/pages/Scalping.tsx` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-02 | `src/pages/Scalping.tsx` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-03 | `src/pages/Scalping.tsx` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-04 | `src/pages/Scalping.tsx` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-05 | `src-tauri/src/scalping/service/orders.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-06 | `src-tauri/src/scalping/service/mod.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-07 | `src-tauri/src/scalping/service/orders.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-08 | `src-tauri/src/scalping/service/orders.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-09 | `src-tauri/src/scalping/store.rs` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-10 | `src-tauri/src/services/batch_order_service.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-11 | `src-tauri/src/scalping/service/orders.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-12 | `src/lib/scalpingRows.ts` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-13 | `src/lib/scalpingTick.ts` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-14 | `src-tauri/src/scalping/monitor/predefined.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-15 | `src-tauri/src/scalping/monitor/predefined.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-16 | `src/lib/scalpingPredefinedStop.ts` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-17 | `src/hooks/useTrailingSL.ts` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-18 | `src-tauri/src/scalping/service/mod.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-19 | `src-tauri/src/risk/position.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-20 | `src-tauri/src/risk/position.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-21 | `src-tauri/src/scalping/monitor/mod.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-22 | `src-tauri/src/scalping/monitor/mod.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-23 | `src-tauri/src/scalping/monitor/exits.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-24 | `src-tauri/src/scalping/monitor/exits.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-25 | `src-tauri/src/scalping/monitor/reconcile.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-26 | `src-tauri/src/scalping/monitor/exits.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-27 | `src-tauri/src/scalping/monitor/attempt.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-28 | `src-tauri/src/scalping/monitor/sending.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-29 | `src-tauri/src/scalping/monitor/attempt.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-30 | `src-tauri/src/scalping/monitor/mod.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-31 | `src-tauri/src/scalping/monitor/exits.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-32 | `src-tauri/src/scalping/monitor/exits.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-33 | `src-tauri/src/scalping/unconfirmed.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-34 | `src-tauri/src/scalping/unconfirmed.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-35 | `src/components/scalping/StopsUnavailable.tsx` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-36 | `src-tauri/src/scalping/monitor/mod.rs` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-37 | `src-tauri/src/services/broker_switch.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-38 | `src-tauri/src/services/update/warning.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-39 | `src-tauri/src/scalping/service/mode.rs` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-40 | `src/hooks/useUnderWay.ts` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-41 | `src/lib/scalpingRows.ts` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-42 | `src/components/scalping/SetSLDialog.tsx` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-43 | `src/lib/trading/bookMode.ts` | [scalping](../bdd/scalping.feature) | 5 of 5 |
| FR-SCL-44 | `src-tauri/src/scalping/monitor/predefined.rs` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-45 | `src/components/scalping/StopNote.tsx` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-46 | `src-tauri/src/scalping/monitor/attempt.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-47 | `src-tauri/src/scalping/monitor/reads.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-48 | `src-tauri/src/scalping/monitor/blind.rs` | [scalping](../bdd/scalping.feature) | 6 of 6 |
| FR-SCL-49 | `src-tauri/src/scalping/monitor/exits.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-50 | `src-tauri/src/scalping/monitor/closing.rs` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-51 | `src-tauri/src/scalping/monitor/reconcile.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-52 | `src-tauri/src/scalping/monitor/telling.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-53 | `src-tauri/src/scalping/monitor/closing.rs`, `src-tauri/src/scalping/monitor/attempt.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-54 | `src-tauri/src/scalping/monitor/unfinished.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-55 | `src-tauri/src/scalping/monitor/attempt.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-56 | `src-tauri/src/scalping/monitor/unfinished.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-57 | `src-tauri/src/scalping/monitor/unfinished.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-58 | `src-tauri/src/scalping/monitor/rest.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-59 | `src-tauri/src/scalping/monitor/held_orders.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-60 | `src-tauri/src/scalping/unconfirmed.rs`, `src-tauri/src/scalping/monitor/blind.rs` | [scalping](../bdd/scalping.feature) | 1 of 1 |
| FR-SCL-61 | `src-tauri/src/scalping/monitor/rest.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-62 | `src-tauri/src/scalping/monitor/idle.rs`, `src/lib/scalpingRows.ts` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-63 | `src-tauri/src/brokers/common/mapping.rs`, `src-tauri/src/scalping/monitor/attempt.rs` | [scalping](../bdd/scalping.feature) | 2 of 2 |
| FR-SCL-64 | `src-tauri/src/scalping/monitor/one_product.rs` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-70 | `src-tauri/src/services/order_service/close_all.rs`, `src-tauri/src/services/order_service/smart.rs` | [scalping](../bdd/scalping.feature) | 8 of 8 |
| FR-SCL-71 | `src-tauri/src/scalping/monitor/shares.rs` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-72 | `src-tauri/src/scalping/monitor/predefined.rs` | [scalping](../bdd/scalping.feature) | 3 of 3 |
| FR-SCL-73 | `src-tauri/src/scalping/monitor/leftover.rs` | [scalping](../bdd/scalping.feature) | 4 of 4 |
| FR-SCL-74 | `src/components/scalping/SetSLDialog.tsx` | [scalping](../bdd/scalping.feature) | 1 of 1 |

## [The server build](server-build.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-SRV-01 | `src-tauri/src/headless/cli.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-02 | `src-tauri/src/headless/cli.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-03 | `src-tauri/src/headless/serve.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-04 | `src-tauri/src/headless/cli.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-05 | `src-tauri/src/headless/account.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-06 | `src-tauri/src/headless/settings.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-07 | `src-tauri/src/headless/status.rs` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-08 | `src-tauri/src/headless/cli.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-09 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-10 | `src-tauri/src/services/setup_link.rs` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-11 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-12 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-13 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-14 | `src-tauri/src/headless/account.rs` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-15 | `src-tauri/src/headless/two_factor.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-16 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-17 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-18 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-19 | `server/install/install.sh` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-20 | `server/install/install-multi.sh` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-21 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-22 | `server/nginx/openalgo-default.conf` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-23 | `server/nginx/openalgo.conf.template` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-24 | `server/nginx/openalgo.conf.template` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-25 | `src-tauri/src/server/source.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-26 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-27 | `server/nginx/openalgo-http.conf` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-28 | `server/nginx/openalgo.conf.template` | [server_build](../bdd/server_build.feature) | 0 of 1 |
| FR-SRV-29 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-30 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-31 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-32 | `server/install/lib/common.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-33 | `server/install/update.sh` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-34 | `server/install/update.sh` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-35 | `server/install/change-domain.sh` | [server_build](../bdd/server_build.feature) | 4 of 4 |
| FR-SRV-36 | `server/install/openalgo-ctl` | [server_build](../bdd/server_build.feature) | 4 of 4 |
| FR-SRV-37 | `server/install/openalgo-ctl` | [server_build](../bdd/server_build.feature) | 1 of 2 |
| FR-SRV-38 | `server/packaging/debian/prerm` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-39 | `Dockerfile` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-40 | `docker-compose.yaml` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-41 | `.github/workflows/server.yml` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-42 | `src-tauri/src/server/routes/settings.rs` | [server_build](../bdd/server_build.feature) | 1 of 1 |
| FR-SRV-43 | `src/components/auth/StartFreshCard.tsx` | [server_build](../bdd/server_build.feature) | 1 of 2 |
| FR-SRV-44 | `server/install/update.sh` | [server_build](../bdd/server_build.feature) | 3 of 3 |
| FR-SRV-45 | `server/install/install.sh` | [server_build](../bdd/server_build.feature) | 2 of 2 |
| FR-SRV-46 | `server/install/openalgo-ctl` | [server_build](../bdd/server_build.feature) | 4 of 4 |

## [Sign-in and security](sign-in-and-security.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-SEC-01 | `src-tauri/src/services/auth_service.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-02 | `src-tauri/src/security/account_rules.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-03 | `src-tauri/src/services/auth_service.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-04 | `src-tauri/src/services/auth_service.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-05 | `src-tauri/src/session/web.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-06 | `src-tauri/src/server/routes/auth.rs` | [sign_in](../bdd/sign_in.feature) | 3 of 3 |
| FR-SEC-07 | `src-tauri/src/security/totp.rs` | [sign_in](../bdd/sign_in.feature) | 3 of 3 |
| FR-SEC-08 | `src-tauri/src/services/two_factor_service.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-09 | `src-tauri/src/server/ratelimit.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-10 | `src-tauri/src/server/ratelimit.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-11 | `src-tauri/src/server/sign_in_proofs.rs` | [sign_in](../bdd/sign_in.feature) | 3 of 3 |
| FR-SEC-12 | `src-tauri/src/server/session_checks.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-13 | `src-tauri/src/session/web.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-14 | `src-tauri/src/session/boundary.rs` | [sign_in](../bdd/sign_in.feature) | 3 of 3 |
| FR-SEC-15 | `src-tauri/src/services/auth_service.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-16 | `src-tauri/src/services/auth_service.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-17 | `src-tauri/src/security/sign_in.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-18 | `src-tauri/src/security/mod.rs` | [sign_in](../bdd/sign_in.feature) | 3 of 3 |
| FR-SEC-19 | `src-tauri/src/security/migration.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-20 | `src-tauri/src/security/migration.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-21 | `src-tauri/src/security/account_rules.rs` | [sign_in](../bdd/sign_in.feature) | 2 of 2 |
| FR-SEC-22 | `src-tauri/src/services/auth_service.rs` | [sign_in](../bdd/sign_in.feature) | 1 of 1 |
| FR-SEC-23 | `src-tauri/src/services/apikey_service.rs` | [security_and_access](../bdd/security_and_access.feature) | 2 of 2 |
| FR-SEC-24 | `src-tauri/src/server/ratelimit.rs` | [security_and_access](../bdd/security_and_access.feature) | 2 of 2 |
| FR-SEC-25 | `src-tauri/src/server/source.rs` | [security_and_access](../bdd/security_and_access.feature) | 4 of 4 |
| FR-SEC-26 | `src-tauri/src/services/monitor.rs` | [security_and_access](../bdd/security_and_access.feature) | 3 of 3 |
| FR-SEC-27 | `src-tauri/src/db/sqlite/monitor/bans.rs` | [security_and_access](../bdd/security_and_access.feature) | 3 of 3 |
| FR-SEC-28 | `src-tauri/src/server/origin.rs` | [security_and_access](../bdd/security_and_access.feature) | 3 of 3 |
| FR-SEC-29 | `src-tauri/src/server/routes/mod.rs` | [security_and_access](../bdd/security_and_access.feature) | 3 of 3 |
| FR-SEC-30 | `src-tauri/src/device_auth/settings.rs` | [security_and_access](../bdd/security_and_access.feature) | 2 of 2 |
| FR-SEC-31 | `src-tauri/src/device_auth/service/approval.rs` | [security_and_access](../bdd/security_and_access.feature) | 4 of 4 |
| FR-SEC-32 | `src-tauri/src/device_auth/guard.rs` | [security_and_access](../bdd/security_and_access.feature) | 3 of 3 |
| FR-SEC-33 | `src-tauri/src/device_auth/service/refresh.rs` | [security_and_access](../bdd/security_and_access.feature) | 2 of 2 |
| FR-SEC-34 | `src-tauri/src/device_auth/service/sign_out.rs` | [security_and_access](../bdd/security_and_access.feature), [sign_in](../bdd/sign_in.feature) | 4 of 4 |
| FR-SEC-35 | `src/pages/monitoring/SecurityDashboard.tsx` | [security_and_access](../bdd/security_and_access.feature) | 2 of 2 |

## [Strategy module and risk management](strategy-module-rms.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-RMS-01 | `src-tauri/src/strategy/validate.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-02 | `src-tauri/src/strategy/validate.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-03 | `src-tauri/src/strategy/validate.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-04 | `src-tauri/src/strategy/store/management.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-05 | `src-tauri/src/strategy/engine/start.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-06 | `src-tauri/src/server/routes/strategy_module.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-07 | `src-tauri/src/strategy/dispatch.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-08 | `src-tauri/src/strategy/dispatch.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-09 | `src-tauri/src/strategy/dispatch.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-10 | `src-tauri/src/strategy/resolver.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-11 | `src-tauri/src/strategy/start_claim.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-12 | `src-tauri/src/strategy/start_claim.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-13 | `src-tauri/src/strategy/engine/start.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-14 | `src-tauri/src/strategy/engine/start.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-15 | `src-tauri/src/risk/models.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 3 of 3 |
| FR-RMS-16 | `src-tauri/src/strategy/tick_feed/pending.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-17 | `src-tauri/src/risk/mod.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-18 | `src-tauri/src/risk/position.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-19 | `src-tauri/src/risk/aggregate.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-20 | `src-tauri/src/strategy/engine/exits.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-21 | `src-tauri/src/strategy/engine/ticks.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 3 of 3 |
| FR-RMS-22 | `src-tauri/src/strategy/engine/ticks.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 3 of 3 |
| FR-RMS-23 | `src-tauri/src/strategy/engine/exits.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-24 | `src-tauri/src/strategy/engine/exits.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-25 | `src-tauri/src/strategy/order_events.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 4 of 4 |
| FR-RMS-26 | `src-tauri/src/strategy/engine/exits.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-27 | `src-tauri/src/strategy/reconcile.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-28 | `src-tauri/src/strategy/reconcile.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-29 | `src-tauri/src/strategy/engine/stop.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-30 | `src-tauri/src/strategy/engine/stop.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-31 | `src-tauri/src/strategy/engine/stop.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-32 | `src-tauri/src/strategy/engine/kill_switch.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 5 of 5 |
| FR-RMS-33 | `src-tauri/src/strategy/scheduler.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-34 | `src-tauri/src/strategy/scheduler.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-35 | `src-tauri/src/strategy/scheduler.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-36 | `src-tauri/src/strategy/recovery.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 4 of 4 |
| FR-RMS-37 | `src-tauri/src/strategy/recovery.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-38 | `src-tauri/src/strategy/signals.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-39 | `src-tauri/src/strategy/signals/entries.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-40 | `src-tauri/src/strategy/store/management.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-41 | `src-tauri/src/strategy/webhook/pipeline.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-42 | `src-tauri/src/strategy/store.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 2 of 2 |
| FR-RMS-43 | `src-tauri/src/strategy/store/by_mode.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |
| FR-RMS-44 | `src-tauri/src/strategy/recovery.rs` | [strategy_module_rms](../bdd/strategy_module_rms.feature) | 1 of 1 |

## [Webhooks and the tunnel](webhooks.md)

| Requirement | Owned by | Scenarios | Tested |
| --- | --- | --- | --- |
| FR-HOOK-01 | `src/pages/TradingView.tsx` | [webhooks](../bdd/webhooks.feature) | 2 of 2 |
| FR-HOOK-02 | `src/pages/GoCharting.tsx` | [webhooks](../bdd/webhooks.feature) | 0 of 1 |
| FR-HOOK-03 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-04 | `src-tauri/src/strategy/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-05 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-06 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-07 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-08 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-09 | `src-tauri/src/chartink/mod.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-10 | `src-tauri/src/services/core.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-11 | `src-tauri/src/server/ratelimit.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-12 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 2 of 2 |
| FR-HOOK-13 | `src-tauri/src/server/ratelimit.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-14 | `src-tauri/src/chartink/webhook.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-15 | `src-tauri/src/server/envelope.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-16 | `src-tauri/src/server/source.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-17 | `src-tauri/src/services/tunnel/mod.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-18 | `src-tauri/src/services/tunnel/supervisor.rs` | [webhooks](../bdd/webhooks.feature) | 2 of 2 |
| FR-HOOK-19 | `src-tauri/src/server/tunnel.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-20 | `src-tauri/src/server/source.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-21 | `src-tauri/src/services/tunnel/supervisor.rs` | [webhooks](../bdd/webhooks.feature) | 2 of 2 |
| FR-HOOK-22 | `src-tauri/src/services/tunnel/settings.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-23 | `src-tauri/src/server/tunnel/serve.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-24 | `src-tauri/src/server/tunnel.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-25 | `src-tauri/src/server/routes/settings.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
| FR-HOOK-26 | `src-tauri/src/server/source.rs` | [webhooks](../bdd/webhooks.feature) | 1 of 1 |
