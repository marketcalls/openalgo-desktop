# Behaviour scenarios

What OpenAlgo Desktop does, as Given, When, Then scenarios, one file for each
area. They follow the requirements in [docs/prd](../prd/README.md): the tag
above a scenario, such as `@FR-ORD-04`, is the requirement it shows.

These files are documentation. Nothing runs them: each scenario instead names
the automated test that proves it, and those tests run on every change.

## Reading a scenario

```gherkin
  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "market_order_fills_at_the_far_side_of_the_quote"
  @FR-SBX-12
  Scenario: A MARKET order pays the spread
```

| Line or tag | Meaning |
| --- | --- |
| `# Source:` | The code that owns the behaviour |
| `# Test:` | The file and the name of the test that proves it |
| `@FR-...` | The requirement it shows |
| `@no-automated-test` | No test proves it yet; check it by hand before a release that touches it |
| `@desktop`, `@server` | Holds in that build only; without either, in both |
| `@scheduled` | Its test is a benchmark or soak run that runs by the clock, not on every change |

## Inventory

As of 2.0.0: 28 files, 1545 scenarios (319 of them outlines with several
examples), 9 without an automated test.

| File | About | Scenarios | Outlines | No automated test |
| --- | --- | --- | --- | --- |
| [account.feature](account.feature) | Books, funds, margin and P&L | 55 | 13 | 1 |
| [action_center.feature](action_center.feature) | Semi-Auto and the Action Center | 10 | 1 | 0 |
| [agent.feature](agent.feature) | The Agent and the chart Assistant | 526 | 145 | 0 |
| [analysis_tools.feature](analysis_tools.feature) | Options and analysis tools | 50 | 8 | 1 |
| [app_lifecycle.feature](app_lifecycle.feature) | Starting, quitting, sleeping and updating | 37 | 6 | 0 |
| [broker_inventory.feature](broker_inventory.feature) | The brokers OpenAlgo knows | 4 | 2 | 0 |
| [broker_sessions.feature](broker_sessions.feature) | Broker keys, sign-in and sessions | 57 | 5 | 0 |
| [charting_terminal.feature](charting_terminal.feature) | The charting terminal | 46 | 8 | 3 |
| [core_contract.feature](core_contract.feature) | Promises that hold across the whole app | 15 | 1 | 0 |
| [flow.feature](flow.feature) | Flow | 40 | 13 | 0 |
| [gtt_orders.feature](gtt_orders.feature) | GTT orders | 11 | 2 | 0 |
| [historify.feature](historify.feature) | Historify | 35 | 7 | 0 |
| [market_data.feature](market_data.feature) | Symbols, prices and the market calendar | 24 | 6 | 0 |
| [mcp.feature](mcp.feature) | AI programs over MCP | 21 | 9 | 0 |
| [messaging.feature](messaging.feature) | Messages on Telegram, WhatsApp, Slack and Discord | 31 | 14 | 0 |
| [monitoring_and_health.feature](monitoring_and_health.feature) | Health, diagnostics and logs | 28 | 2 | 0 |
| [openscript_live_runs.feature](openscript_live_runs.feature) | OpenScript live runs | 35 | 6 | 0 |
| [order_outcomes.feature](order_outcomes.feature) | What became of an order | 33 | 2 | 0 |
| [orders.feature](orders.feature) | Placing, changing and cancelling orders | 28 | 2 | 0 |
| [rest_api_inventory.feature](rest_api_inventory.feature) | The REST API | 20 | 5 | 0 |
| [sandbox.feature](sandbox.feature) | Sandbox mode | 50 | 4 | 0 |
| [scalping.feature](scalping.feature) | The scalping terminal | 124 | 12 | 0 |
| [security_and_access.feature](security_and_access.feature) | Who may reach OpenAlgo | 34 | 0 | 0 |
| [server_build.feature](server_build.feature) | OpenAlgo on the trader's own server | 66 | 12 | 3 |
| [sign_in.feature](sign_in.feature) | Signing in to OpenAlgo | 38 | 2 | 0 |
| [strategy_module_rms.feature](strategy_module_rms.feature) | Strategy module and risk management | 64 | 15 | 0 |
| [webhooks.feature](webhooks.feature) | Webhooks and the tunnel | 28 | 14 | 1 |
| [websocket_feed.feature](websocket_feed.feature) | The live price feed on port 8765 | 35 | 3 | 0 |

The REST endpoints are listed one by one in
[rest_api_inventory.feature](rest_api_inventory.feature), the brokers in
[broker_inventory.feature](broker_inventory.feature), the tools in
[analysis_tools.feature](analysis_tools.feature) and the Flow nodes in
[flow.feature](flow.feature).

## Changing them

- A change of behaviour changes its scenario, its requirement and its test in
  the same commit.
- Open the test you name and check that it proves the scenario. A test with a
  fitting name that checks something else is worse than none.
- A test that is renamed or moved is renamed here too.
- With no test, write `# Test: none` and the tag `@no-automated-test`.
- Write steps a trader or an API client would recognise: what they do, and
  what they see, or what is stored or sent. No function names.
