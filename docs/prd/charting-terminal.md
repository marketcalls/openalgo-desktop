# Charting terminal

The full-screen page at `/charts` where a trader reads charts and trades from
them: one to eight charts, a watchlist, an order dock, drawings, indicators,
price alerts, market replay and OpenScript. It draws with the same charting
engine as OpenAlgo web (`openalgo-charts` 2.7.5). It is for the trader at the
screen, and, through chart sync, for the same trader's phone.

## Scope

In scope, in the desktop app and the server build alike:

- the chart grid, saved workspaces, watchlists and comparisons
- orders from the chart and from the dock
- drawings, built-in and custom indicators, alerts and replay
- chart sync with the trader's own devices, and `/api/v1/chart`
- writing OpenScript studies and strategies, and backtesting them

Out of scope: strategies that run live or in sandbox mode from the Strategies
panel ([openscript-live.md](openscript-live.md)), the Assistant's approvals
([agent-and-mcp.md](agent-and-mcp.md)), what happens to an order once it is
sent ([orders.md](orders.md)), device sign-in itself
([sign-in-and-security.md](sign-in-and-security.md)) and the older
`/tradingview` and `/gocharting` pages.

## Requirements

### Orders from a chart

- **FR-CHT-01** One-Click is off when the terminal is first opened, when its saved state cannot be read, and after a workspace is opened. (`src/pages/Trading.tsx`)
- **FR-CHT-02** With One-Click off, Buy and Sell on a chart open the order ticket filled in with what would be sent, and send nothing by themselves. (`src/lib/trading/terminal.ts`)
- **FR-CHT-03** Before a ticket opens or an order goes, the chart refuses a quantity over the freeze limit, a stop on the wrong side of the last price, an instrument that is quote-only and a computed chart, and says why. (`src/lib/trading/terminal.ts`)
- **FR-CHT-04** With One-Click on, a second click within 120 ms is taken as the same click and sends no second order. (`src/lib/trading/terminal.ts`)
- **FR-CHT-05** No order, change or cancellation leaves the terminal while market replay is choosing, loading or playing, or while a workspace is loading. (`src/lib/trading/terminal.ts`)
- **FR-CHT-06** In Semi-Auto the chart says that the order waits in Action Center, and does not report it as failed. (`src/lib/trading/semiAutoQueue.ts`)
- **FR-CHT-07** Closing, halving and reversing a position from the chart menu ask first, naming side, quantity, product and whether it goes to the broker or the sandbox; a question that is open when OpenAlgo changes between Live and Sandbox is taken back, and the trader is told; reversing closes the position and opens a ticket for the new side without sending it. (`src/components/trading/ChartPane.tsx`)
- **FR-CHT-08** Half of a position is not sold when the position changed after the menu was opened. (`src/components/trading/ChartPane.tsx`)
- **FR-CHT-09** The dock lists the orders, positions, trades and GTT orders of every symbol, and cancels one order or closes one position from its row. A close from the dock, and Close position and Reverse position on the chart, act only in the mode the terminal shows; when OpenAlgo is in the other one nothing is closed, the trader is told, and the terminal shows that mode. (`src/components/trading/dock/orderActions.ts`)

### Charts, layouts and watchlists

- **FR-CHT-10** The grid shows one to eight charts in seven layouts; each chart keeps its own symbol, interval, chart type and studies. (`src/lib/chart/layouts.tsx`)
- **FR-CHT-11** A saved workspace replaces the charts on screen only when all of its charts have loaded; if one fails, the old grid stays. (`src/lib/trading/workspaceTransition.ts`)
- **FR-CHT-12** A custom interval is built from history the broker has and follows the exchange's sessions and holidays; one the broker cannot supply is not offered. (`src/lib/trading/timeframeFeed.ts`)
- **FR-CHT-13** Typing a letter on a chart opens the symbol search and a digit the interval box; keys typed into a field, a dialog or the order ticket stay there. (`src/lib/trading/quickEntry.ts`)
- **FR-CHT-14** Watchlists are kept by OpenAlgo, 50 lists of up to 250 instruments, and belong to the signed-in trader. (`src-tauri/src/db/sqlite/watchlist.rs`)
- **FR-CHT-15** The watchlist shows a dash, not a zero, for a price or a change that is not known, and an error with Retry when the lists cannot be loaded. (`src/components/trading/WatchlistPanel.tsx`)

### Drawings, indicators and alerts

- **FR-CHT-16** Every drawing tool of the charting engine is on the drawing rail exactly once. (`src/lib/trading/drawTools.tsx`)
- **FR-CHT-17** Drawings belong to the instrument they were drawn on: they leave with the symbol, come back with it and survive a restart and an upgrade. (`src/lib/trading/drawingScope.ts`)
- **FR-CHT-18** All drawings of a chart are removed only after the trader confirms. (`src/components/trading/ChartPane.tsx`)
- **FR-CHT-19** A study on a higher timeframe loads its own history and draws confirmed values only. (`src/lib/trading/timeframeFeed.ts`)
- **FR-CHT-20** A `.js` file in the `indicators` folder of the data folder is offered beside the built-in indicators the next time the picker opens, without a restart; a file that fails to load is reported and does not stop the others. (`src/lib/trading/customIndicators.ts`)
- **FR-CHT-21** Custom indicator files are served to the signed-in trader only, and nothing outside that folder can be read through them. (`src-tauri/src/trading/indicators.rs`)
- **FR-CHT-22** A price alert set to fire once fires once, also across a reload, and never during replay. (`src/lib/trading/alertRuntime.ts`)
- **FR-CHT-23** An alert tells the trader by sound and desktop notification; Telegram, WhatsApp, Slack and Discord only when chosen, and one that refuses does not stop the others. (`src/lib/trading/alertDelivery.ts`)
- **FR-CHT-24** Alerts are judged by the open terminal only, and the Alerts panel says so; what fired is kept for 90 days. (`src-tauri/src/db/sqlite/alert_log.rs`)

### Chart sync

- **FR-CHT-25** A change to the chart setup is saved to OpenAlgo 2 seconds later as one save, and panning, zooming or an alert that fires saves nothing. (`src/hooks/useChartSync.ts`)
- **FR-CHT-26** Only the signed-in session and a device allowed to read charts can read the setup; an API key cannot, and through the ngrok tunnel only a device can. (`src-tauri/src/server/routes/chart_sync.rs`)
- **FR-CHT-27** No password, key or token leaves with a chart setup: one found in a save is removed and counted, and when the stored credentials cannot be read, saving and reading pause. (`src-tauri/src/trading/chart_sync/credentials.rs`)
- **FR-CHT-28** A device gets the charts, the watchlists and the source of OpenScript studies, never a custom JavaScript indicator. (`src-tauri/src/trading/chart_sync/modules/mod.rs`)
- **FR-CHT-29** One part of a setup that cannot be stored is left out and named, and the rest is stored. (`src-tauri/src/trading/chart_sync/service/save.rs`)
- **FR-CHT-30** A setup saved by one browser is not overwritten by an older copy another browser holds. (`src-tauri/src/trading/chart_sync/service/save.rs`)
- **FR-CHT-31** The trader hears about a failing chart sync only while a device reads charts. (`src/hooks/useChartSync.ts`)
- **FR-CHT-32** `/api/v1/chart` keeps an API client's own chart preferences under their names, as the web does, up to 1 MB each. (`src-tauri/src/services/chart_prefs_service.rs`)

### OpenScript in the terminal

- **FR-CHT-33** A script with an error is reported with its line and does not run; a warning does not stop it. (`src/lib/trading/openscriptFiles.ts`)
- **FR-CHT-34** A script is saved with the program compiled from exactly that text; a program of another text is refused and the saved one stays. (`src-tauri/src/trading/scripts.rs`)
- **FR-CHT-35** Unsaved edits survive closing the panel, changing script and reloading the page, and are thrown away only when the trader says so. (`src/lib/trading/openscriptDrafts.ts`)
- **FR-CHT-36** A backtest runs a saved strategy over the broker's history in the background, places no order, and says so in words when there are no bars or more than 100,000. (`src/lib/trading/backtestRun.ts`)
- **FR-CHT-37** A backtest counts with the instrument's own tick size, lot size and session, and says when it had to assume them. (`src/lib/trading/instrumentFacts.ts`)
- **FR-CHT-38** A strategy the engine compiles and would backtest wrongly is refused, with the reason and what to write instead, and no figure of it is shown: a stop or target by `exit()` or `order.bracket()`, `closeOnSessionEnd = true`, closing a position counted in lots, a stop and a limit in one order, and an option an input gives a word the engine does not know. (`src/lib/trading/backtestFaults.ts`)

## Limits and defaults

| What | Value | Read from |
| --- | --- | --- |
| Charts in a grid | 1 to 8 | `src/lib/chart/layouts.tsx` |
| Watchlists, instruments in one, name length | 50, 250, 64 characters | `src-tauri/src/db/sqlite/watchlist.rs`, `src-tauri/src/server/routes/watchlist.rs` |
| Fired alerts kept | 90 days, 10,000 entries | `src-tauri/src/db/sqlite/alert_log.rs` |
| Custom indicator file | 4 MB | `src-tauri/src/trading/indicators.rs` |
| OpenScript source, compiled program | 256 KB, 512 KB | `src-tauri/src/trading/scripts.rs` |
| Bars in a backtest | 100,000 | `src/lib/trading/backtestRun.ts` |
| Chart sync, one save | 1 MiB, 1,000 drawing documents, 250,000 values | `src-tauri/src/trading/chart_sync/mod.rs` |
| Chart sync, grid or drawings of one instrument | 512 KiB | same |
| Chart sync, stored | 2,000 instruments and 8 MiB of drawings; the oldest go first, never those on screen | same |
| Scripts and indicators listed for a device | 64 of each, 256 KiB each, 4 MiB in all | `src-tauri/src/trading/chart_sync/modules/mod.rs` |
| Chart sync reads and saves | 60 a minute each, summary 30 a minute | `src-tauri/src/server/routes/chart_sync.rs` |
| Name the orders carry | `chart-trading` | `src/lib/trading/terminal.ts` |

## Different from OpenAlgo web

- Custom indicators and scripts live in the `indicators` and `openscript`
  folders of the app's data folder, not in the web's `strategies` folder:
  there is no code checkout to put them in.
- A chart sync save is counted per browser session, so another browser of the
  same trader cannot use up the terminal's allowance.
- While OpenAlgo is locked, chart sync says to sign in to OpenAlgo; the web
  has no locked state.
- A device is told that custom indicators "run in OpenAlgo Desktop", which is
  the app the trader has.

The full list, with the reasons, is in
[chart-sync.md](../port/chart-sync.md).

## Related

- Scenarios: [charting_terminal.feature](../bdd/charting_terminal.feature)
- User guide: [32 - Charting Terminal](../userguide/32-charting-terminal/README.md)
- [custom-indicators.md](../custom-indicators.md),
  [openscript.md](../openscript.md), [mobile.md](../mobile.md)
- Prices the charts read: [market-data.md](market-data.md)
