# OpenAlgo Desktop: Product Requirements

What OpenAlgo Desktop promises, as it is in version 1.0.14. This is not a
roadmap ([roadmap.md](../roadmap.md) is) and not a design
([architecture.md](../architecture.md) is). This page covers the whole product
and what holds everywhere; each area has its own page, listed under
[Areas](#areas). The behaviour behind each requirement is written as scenarios
in [docs/bdd](../bdd/README.md), and
[PRD_TRACEABILITY.md](PRD_TRACEABILITY.md) says which scenario covers which
requirement.

## Purpose

OpenAlgo Desktop lets one trader run their own algorithmic trading platform on
their own computer, or on their own Linux server, with their own broker
account. It does what [OpenAlgo web](https://github.com/marketcalls/openalgo)
does, without Python, a database server or a configuration file to set up. The
trader's keys, orders and data stay on the trader's machine.

## Who it is for

| User | What they do with it |
| --- | --- |
| Trader at the screen | Connects a broker, watches prices, places and manages orders, trades from the chart or the scalping terminal, tries ideas in sandbox mode first |
| Trader with alerts | Sends orders from TradingView, GoCharting, Chartink, Amibroker or Excel |
| Strategy trader | Runs multi-leg options strategies, OpenScript strategies and Flow workflows with stops, targets and schedules |
| API developer | Writes against `/api/v1` and the WebSocket feed, mostly with the OpenAlgo Python SDK |
| AI user | Asks the built-in Agent, or connects an AI client over MCP, and approves the orders it proposes |
| Server owner | Runs `openalgo-server` on a Linux server with their own domain, so trading goes on with their computer off |

## What success means

1. A client written for OpenAlgo web works against the desktop with nothing
   changed but, at most, the address.
2. An order is placed at most once, and the trader always learns what became
   of it, including when nobody can know yet.
3. Protection (stops, targets, square-offs) keeps working through slow
   answers, reconnects and restarts, or the trader is told that it does not.
4. Nobody but the signed-in trader can read the trader's secrets or trade with
   them.
5. A trader who is no developer can install it, sign in, connect a broker and
   understand every message they see.

## What it is not

- Not a multi-user or hosted service: one installation, one trader, one broker
  logged in at a time.
- Not a source of advice, and not a broker: orders go to the trader's own
  broker account.
- No Python inside: the Python Strategy Host (`/python`) and the pandas
  backtesters (Portfolio Backtester, SIP Backtester, Portfolio Analyzer) are
  not in the app. Python strategies run as ordinary scripts with the SDK.
- Not for the Raspberry Pi: use OpenAlgo web there.

## Two builds

| | Desktop app | Server build (`openalgo-server`) |
| --- | --- | --- |
| Runs on | Windows 10 and 11 (x64), Windows 11 on ARM64, macOS 13.3 or later (Intel and Apple Silicon), Linux with a desktop (x64 and ARM64) | Ubuntu 22.04 or newer and Debian 12 or newer (x64 and ARM64), or Docker |
| Opened in | Its own window, or a browser on the same computer | A browser at the trader's own domain, over HTTPS |
| Reached at | `127.0.0.1:5000` (app, API, broker callbacks, MCP) and `127.0.0.1:8765` (feed) | nginx on ports 80 and 443; the app itself listens on `127.0.0.1` only |
| Trades while | The app is open and the computer is awake | The server is up and the trader has signed in since its last start |
| Webhooks from the internet | Through the built-in ngrok tunnel | Directly |
| Updates | A notice in the app | `update.sh` |

Both are the same code, screens, API and engine. What differs is listed in
[Server build](server-build.md).

## Areas

| Area | Requirements | Page |
| --- | --- | --- |
| Accounts, sign-in, API keys, access | FR-SEC | [sign-in-and-security.md](sign-in-and-security.md) |
| Start, quit, sleep, data, updates, health, logs | FR-APP | [app-lifecycle.md](app-lifecycle.md) |
| Server build, installers, Docker | FR-SRV | [server-build.md](server-build.md) |
| Brokers and their sessions | FR-BRK | [brokers.md](brokers.md) |
| Orders, outcomes, Action Center, GTT | FR-ORD | [orders.md](orders.md) |
| Books, funds, margin, P&L | FR-ACC | [account.md](account.md) |
| Sandbox mode | FR-SBX | [sandbox.md](sandbox.md) |
| REST API | FR-API | [rest-api.md](rest-api.md) |
| Symbols, prices and the WebSocket feed | FR-MKT | [market-data.md](market-data.md) |
| Charting terminal | FR-CHT | [charting-terminal.md](charting-terminal.md) |
| Scalping terminal | FR-SCL | [scalping.md](scalping.md) |
| Options and analysis tools | FR-TOOL | [options-and-analysis-tools.md](options-and-analysis-tools.md) |
| Historify | FR-HIS | [historify.md](historify.md) |
| Strategy module and risk management | FR-RMS | [strategy-module-rms.md](strategy-module-rms.md) |
| OpenScript live runs | FR-OSC | [openscript-live.md](openscript-live.md) |
| Flow | FR-FLOW | [flow.md](flow.md) |
| Webhooks and the tunnel | FR-HOOK | [webhooks.md](webhooks.md) |
| Telegram, WhatsApp, Slack, Discord, alerts | FR-MSG | [messaging.md](messaging.md) |
| Agent and MCP | FR-AI | [agent-and-mcp.md](agent-and-mcp.md) |

## Requirements that hold everywhere

### The same contract as OpenAlgo web

- **FR-CORE-01** Every REST answer recorded from OpenAlgo web is given by the desktop too: the same status, keys, value types and errors, apart from the fields and web defects declared with a reason. (`src-tauri/tests/it/api_v1_contract.rs`)
- **FR-CORE-02** Every `/api/v1` endpoint of the web is served, or is named as not served with the reason. (`src-tauri/tests/it/api_v1_inventory.rs`)
- **FR-CORE-03** The WebSocket feed answers recorded sessions of the web's feed message for message. (`src-tauri/tests/it/feed_conformance.rs`)
- **FR-CORE-04** The MCP tools have the web's names, descriptions and inputs. (`src-tauri/tests/it/mcp_contract.rs`)

### One trader's own machine

- **FR-CORE-05** Every setting and credential is entered in the app and kept in its data folder; there is no `.env` file. The app listens on `127.0.0.1:5000` and `127.0.0.1:8765` until the trader changes that. (`src-tauri/src/config.rs`)

### Messages for a trader

- **FR-CORE-06** An answer never carries a database error, a file path or a key's name: the trader gets a plain sentence and the detail goes to the log. (`src-tauri/src/error.rs`)

### A process that runs all day

- **FR-CORE-07** Every cache has a size limit and an expiry, and is listed with what clears it. (`src-tauri/src/cache.rs`)
- **FR-CORE-08** Signing in and out, reconnecting and trading for days leaves memory, open files and background tasks where they were. (`src-tauri/tests/it/soak.rs`)

### Quality targets

Measured by benchmarks that run every night at 03:00 IST
(`.github/workflows/perf.yml`), not on every change; the results are in
[perf.md](../audit/perf.md).

- **FR-CORE-09** From a price reaching the app to a stop, target or trailing decision takes under 50 ms for 99 of 100 prices, at 1,000 subscribed symbols and 2,000 prices a second. (`src-tauri/tests/it/perf/tick_to_risk.rs`)
- **FR-CORE-10** After the broker's order connection drops, the order book is reconciled within 5 seconds of the reconnect. (`src-tauri/tests/it/perf/reconnect.rs`)
- **FR-CORE-11** An order waits under 20 ms for the database in 99 of 100 cases while Historify imports data. (`src-tauri/tests/it/perf/sqlite_wait.rs`)
- **FR-CORE-12** No order, position or risk event is lost in a burst of ten times the usual rate. (`src-tauri/tests/it/perf/event_burst.rs`)
- **FR-CORE-13** The monitoring tables stay within their limits and their growth is shown on the Health page. (`src-tauri/tests/it/perf/disk_growth.rs`)

## Rules for every change

[CLAUDE.md](../../CLAUDE.md) holds them: the compatibility contract, the order
path rules, the security model, resource hygiene, testing and code health. A
change that alters a promise on these pages changes the page and its scenario
in the same commit.

## Not proven yet

- No CoinDCX account was available for 1.0.14, and RMoney's new sign-in was not
  tried with a real account: both are tested against stand-in brokers only.
- Windows 10 and 11 PCs, Intel Macs and ARM64 Linux computers have been tested
  by machines, not yet by hand
  ([platform-qualification.md](../release/platform-qualification.md)).
- What each broker has been certified for is in
  [broker-certification.md](../release/broker-certification.md).
