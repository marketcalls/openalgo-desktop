# CLAUDE.md

Guidance for Claude Code working in this repository. This file carries what is
**not discoverable by reading the code**: product context, invariants, runtime
constraints and conventions. Structure and commands are discoverable; read them
from the repo.

## Overview

OpenAlgo Desktop is a **single-user, cross-platform desktop port of OpenAlgo
web** (https://github.com/marketcalls/openalgo, about 2 lakh users). It is built
with Tauri 2, a Rust backend and the OpenAlgo React frontend.

One person installs it on their own machine, signs in, connects one broker and
trades. There is no server to set up and **no `.env` file**: every credential
and setting is entered and managed inside the app. From 1.0.14 the same crate
also builds `openalgo-server`, the app without a window for the trader's own
Linux server (see Server build); it is still one trader per instance.

Target platforms, all first-class:

| Platform | Notes |
| --- | --- |
| Windows 10/11 x64 | NSIS installer, per-user install |
| Windows 11 ARM64 (aarch64-pc-windows-msvc) | NSIS installer, per-user. Every native dependency must compile for it; CI builds, tests and installs it on `windows-11-arm`. |
| macOS Intel and Apple Silicon | `.dmg` |
| Linux x64 | AppImage and `.deb` |
| Linux ARM64 (aarch64) | AppImage and `.deb`. Every native dependency must compile on ARM64 Linux; CI builds it. |
| Linux server, x64 and ARM64 | `openalgo-server` `.deb` (Ubuntu 22.04 or newer, Debian 12 or newer; tested on Ubuntu 22.04 and 24.04, Debian 12 and 13) and the Docker image `ghcr.io/marketcalls/openalgo-server`. See Server build. |

Raspberry Pi is not supported (maintainer, 2026-10-16): it is not a tested or
targeted device, and Pi users run OpenAlgo web, which supports the Pi. The
Linux ARM64 build stays for ARM laptops, desktops and VMs.

OpenAlgo Desktop users run on Windows PCs (x64, and ARM64 from 1.0.12),
Macs, and x64 and ARM64 Linux machines. A change that only works on the machine it was written on is not
done.

## Skills

Detailed procedures live in `.claude/skills/` and load on demand. Use the
skill instead of improvising the procedure:

- **`broker-integration`**: adding or changing a broker (Broker trait, auth
  families, catalog, mapping to OpenAlgo symbols, feeds, fixtures, sign-in
  tests).
- **`web-sync`**: carrying recent OpenAlgo web commits over to the desktop.
- **`fd-audit`**: after any change touching databases, sockets, feeds, spawned
  tasks, caches or registries; also for "too many open files" or rising memory.
- **`verify`**: before claiming a control holds, a bug is fixed or a test
  guards a fix.
- **`security-audit`**: the periodic security review and before a release.
- **`parallel-work`**: running several agents or branches at once, merging
  through a worktree, migration numbering, pausing work.
- **`version-bump`**: changing the app version and preparing a release.
- **`chart-indicator`** and **`openscript`**: writing a custom chart indicator
  or an OpenScript study for the `/trading` terminal.
- **`flow-builder`**: writing, editing or debugging a Flow workflow JSON; it
  checks the result against the desktop's own validator.
- **`react-audit`**: after any change under `src/`: React Doctor (`npm run
  doctor`, pinned in `tools/react-doctor`; CI fails on any error or Bugs or
  Security finding), the fixes this codebase uses, marking a false positive.

## The compatibility contract

**Anything that works against OpenAlgo web must work against OpenAlgo Desktop
unchanged.** The Python SDK, TradingView, Amibroker, Chartink, GoCharting,
Excel and MCP clients are written against the web's wire format. The desktop is
a drop-in replacement for them.

- **`/api/v1/*` on `http://127.0.0.1:5000`** accepts the same requests and
  returns the same responses as the web, field for field: key names, status
  strings, flat versus `{status, data}` envelopes, error shapes, HTTP codes,
  number types, date and timestamp formats.
- **The WebSocket feed on `ws://127.0.0.1:8765`** speaks the web protocol:
  `authenticate`, `subscribe` / `unsubscribe` / `unsubscribe_all`, modes 1/2/3,
  depth 5/20/30/50/200, `market_data` frames, the order-update stream, `ping`, the
  error frame and the 4401 auth-timeout close.
- **The UI** looks and behaves like the web. The frontend is carried over from
  the web nearly verbatim; it is not a redesign.
  - **Approved deviation (maintainer, 2026-10-12): broker keys and the login
    flow follow OpenBull**, not the web. One key set per broker, for as many
    brokers as the trader likes, edited on Broker Configuration
    (`/broker/config`, `pages/BrokerConfig.tsx`); Select Broker (`/broker`)
    is a card grid with an Active / Configured / Not Configured badge; the
    sign-in page goes to `/dashboard` when the broker
    session resumes and to `/broker` otherwise; each form broker logs in on
    a small card (`/broker/<broker>/totp`); the Profile Broker tab is a
    summary. **One broker is logged in at a time**: logging in to another
    asks first, and a completed sign-in always ends any other broker's
    session (`BrokerAuthService::session_lock`). New keys for the logged-in
    broker end its session too, after the same confirm (a session belongs
    to the keys it signed in with); one account per broker is by design.
    Every way a session ends for a switch is refused while Live
    automation, unsettled placements or filling exits depend on it
    (`services::broker_switch`, fed by the order-outcomes service).
    The keys each broker needs
    and their labels come from `brokers/setup_guide.rs`, served by
    `GET /api/broker/list`; the pages keep no broker list. Unchanged: route
    names, `/<broker>/callback` and the default redirect URL, `/api/v1`, the
    feed, the SDK and MCP contracts, and the desktop's sign-in security
    (`docs/codex/18-openbull-login-design-comparison.md`: never OAuth
    `state` as an access token, never raw callback queries in a log, masked
    display apart from replacement inputs).

The contract is defined by the web, not by this repo. Sources, in order of
authority:

1. Golden fixtures recorded from a live web instance, in `tests/fixtures/`
   (REST request/response pairs and WebSocket transcripts). A contract test
   that disagrees with a fixture is a desktop bug.
2. The web docs (the web repo is read-only reference; never edit it):
   `openalgo/docs/api/**`, `docs/prompt/services_documentation.md`,
   `docs/prompt/symbol-format.md`, `docs/prompt/crypto-symbol-format.md`,
   `docs/prompt/order-constants.md`, `docs/prompt/websockets-format.md`,
   `docs/prompt/openalgo python sdk.md`.
3. The web implementation: `restx_api/*.py` and `restx_api/schemas.py` for
   request validation, `services/*.py` for response dicts,
   `websocket_proxy/server.py` for the streaming protocol.

Observed quirks that are part of the contract and must be reproduced, not
"fixed":

- The API key is read from the JSON body. The `X-API-KEY` header is not honoured
  by `/api/v1` endpoints on the web; a client sending only the header gets the
  400 "missing field" error there, and gets the same here.
- `optionsymbol`, `optionchain`, `optiongreeks`, `syntheticfuture` and
  `openposition` return flat objects; `multiquotes` uses `results`.
- Validation errors carry `message` as an object of field errors; business
  errors carry a string. Invalid API key is 403. Wrong HTTP method is 404.
- `/expiry` returns `DD-MMM-YY`; `/optiongreeks` returns `DD-Mon-YYYY`; history
  and ticker candles are epoch seconds; holidays, timings and WebSocket
  timestamps are epoch milliseconds.
- Rate limits are per endpoint and per IP (Flask-Limiter scopes a route's
  limit by its endpoint), moving window, no rate-limit headers, at the web's
  `.sample.env` values: 100 per second, 10 per second for place, modify and
  cancel (options orders and GTT writes included) and smart orders, 30 per
  minute for `optiongreeks`, `sectorrotation`, Telegram and WhatsApp, 5 per
  minute for the Telegram broadcast (`server::ratelimit::api_limits`).
- A `market_data` frame leaves out a quote field the broker's feed does not
  carry, never sends it as 0 (web openalgo#2376, `docs/api/websocket-streaming/quote.md`).
  An adapter says per packet what it carried (`NormalizedTick::absent`,
  `mark_carried`, `mark_cleared`, `extras`, `broker_fields`, number forms,
  `book_absent`: the module doc of `brokers::common::streaming`), and each
  broker's frame follows its own web adapter's keys, names, units and
  types (`feed/dialect/names.rs`, `docs/port/market-data-frames.md`). A
  depth frame before its instrument's first tick leaves out the quote
  fields but keeps `ltp` and `timestamp`, which the SDK's Depth callback
  reads (the web leaves `ltp` out too).
- WebSocket parity is proven broker by broker, not argued (1.0.7): the feed
  corpus (`src-tauri/tests/fixtures/feed_corpus/`, README there) replays a
  broker's raw frames through its real decoder to the public frame and
  compares every key and number with the web adapter's own output
  (`scripts/feed_corpus/web_expected.py`); every difference is declared
  with its kind and reason, and `docs/port/feed-parity-matrix.md`
  (`parity_matrix.py --check`) shows each broker x mode x order stream.

## Ports

| Listener | Shipped default | Development on the maintainer's Mac |
| --- | --- | --- |
| HTTP (UI, `/api/v1`, broker OAuth callbacks, `/mcp`) | `127.0.0.1:5000` | `127.0.0.1:5500` |
| WebSocket feed | `127.0.0.1:8765` | `127.0.0.1:8766` |

The maintainer runs OpenAlgo web on 5000 and 8765 on the same machine, so local
testing uses the development ports. The shipped default stays 5000 and 8765 so
`http://127.0.0.1:5000/dashboard`, SDK base URLs and broker app redirect URLs
(`http://127.0.0.1:5000/<broker>/callback`, byte-identical to the web
convention) carry over from web to desktop untouched. Both ports, the bind host
and the LAN toggle are changeable in-app. Loopback is the default bind; binding
beyond loopback is an explicit user choice.

Debug builds always use the development ports. A release build uses them only
when `OPENALGO_DESKTOP_DEV_PORTS=1` is set. The only other environment variable
is `OPENALGO_MCP_TOKEN`, read by the `mcp` subcommand alone: the MCP client
(Claude Desktop, Claude Code) sets it in its own configuration, the token is
created on the API Key page, and it is never a command-line argument, never
logged and never a `.env` file. Besides these the app reads only
`APPIMAGE`, on Linux: the AppImage runtime sets it to the `.AppImage` file
being run (an OS-runtime variable, never set by the trader, carrying no
secret), and the MCP client configuration names that file instead of the
temporary mount the binary runs from. The app reads no other variables.
(CI's Windows native E2E builds a test-only binary with the `e2e-debug-port`
feature that also reads `OPENALGO_E2E_DEBUG_PORT` and opens a WebView2
debugging port; it never ships: `src-tauri/src/e2e.rs`.)

A port already in use (macOS AirPlay holds 5000 on many Macs) must be reported
to the user in the app with the fix, never only logged.

## Architecture

```
Tauri window ---- loads ----> http://127.0.0.1:5000  (React app, same as web)
                                     |
  External clients (SDK, TradingView, Amibroker, MCP) --+
                                     |
                         axum HTTP server  +  Socket.IO (socketioxide)
                                     |                 ws://:8765 feed server
                               service layer  <---- event bus ----> subscribers
                              /      |       \
                  sandbox engine  broker adapters  symbol master / DBs
                                     |
                           broker REST + streaming feeds
```

- **The Rust server owns everything.** Business logic lives in the service
  layer, never in a Tauri command or an HTTP handler. Commands and handlers
  validate, call a service, and shape the response.
- **The frontend talks HTTP and Socket.IO to the local server**, like the web
  frontend talks to Flask. Tauri `invoke` is reserved for things only the shell
  can do (window control, opening the browser, the account reset and the
  fresh start confirmed in a native dialog, the window proof a sign-in in
  the app window carries, restarting into a downloaded update). This is
  what lets the web frontend be carried over with minimal edits, and what lets a
  browser open the same dashboard.
- **Event driven, like the web.** Every order operation publishes an event on
  the in-process bus (topics mirror the web's `events/` package: `order.placed`,
  `order.failed`, `order.modified`, `order.cancelled`, `order.update`,
  `position.closed`, `orders.all_cancelled`, `basket.completed`,
  `split.completed`, `sandbox.order_filled`, `sandbox.auto_squareoff`,
  `sandbox.t1_settlement`, `analyzer.error`, GTT topics). Subscribers do the side
  effects: logging, Socket.IO pushes (`order_event`, `order_update`,
  `analyzer_update`, `cache_loaded`, `master_contract_download`), alerts. The UI
  refreshes on those pushes; it does not poll. A new side effect is a new
  subscriber, never a line added to the order path.
- **Databases**, mirroring the web's isolation: main SQLite, logs SQLite
  (which also holds the traffic, latency and health tables),
  `sandbox.db` (fully isolated from live), and DuckDB for Historify.
  Column names follow the web schemas so fixtures and ported tests line up.

### Brokers

All 40 web brokers are in scope, Delta Exchange and CoinDCX (crypto) among them. They are built by
**auth family**, not one by one:

| Family | Implementation | Members |
| --- | --- | --- |
| Noren / Finvasia | generic `NorenBroker<Config>` with hooks | shoonya, flattrade, tradesmart, zebu (firstock is separate: own JSON transport) |
| Symphony XTS | generic `XtsBroker<Config>` | fivepaisaxts, jainamxts, compositedge, rmoney, ibulls, wisdom, and others per the audit |
| OAuth redirect | per broker | zerodha, upstox, fyers, dhan, arrow, paytm, aliceblue, pocketful, hdfcsky, hdfcsecurities, rupeezy, nuvama (its feed is plain TCP, through a loopback line relay) |
| Direct login + TOTP | per broker | angel, kotak, mstock, motilal, samco, sahi, tradejini, fivepaisa, nubra, indmoney, groww (TOTP, a pasted token or the saved keys), definedge (texted OTP) |
| Bespoke | per broker | iiflcapital (REST + MQTT), deltaexchange (HMAC, `CRYPTO` exchange, leverage), coindcx (HMAC, `CRYPTO`, leverage, a Socket.IO relay) |

Priority order: zerodha, fyers, upstox, dhan, kotak, groww, angel, then the
families. The broker's only job is translation between its shapes and the
OpenAlgo common symbol, order and streaming formats. **Every book (orders,
trades, positions, holdings) returns OpenAlgo symbols, never broker trading
symbols**, or smart orders and close-position silently mismatch.

The symbol master keeps every web `SymToken` column (`symbol`, `brsymbol`,
`exchange`, `brexchange`, `token`, `expiry` as `DD-MMM-YY`, `strike`,
`lotsize`, `instrumenttype`, `tick_size`). Dropping a column breaks expiry
pickers and option chains.

### Sandbox (analyzer mode) is mandatory

Sandbox mode is a core product, not a demo. With analyzer mode on, **every**
order and account service short-circuits to the sandbox engine before any
broker call, and responses carry the web's analyze-mode shapes.

The engine mirrors the web's `sandbox/` package: 1 crore default capital;
margin blocked on placement and netted against opposite positions; MARKET fills
at LTP (bid/ask when available); LIMIT, SL and SL-M fill from live ticks with a
polling fallback when the feed is stale; weighted-average netting with realized
P&L on reduce and average reset on reversal; T+1 settlement of CNC to holdings;
exchange-aligned MIS auto square-off at the web's configured times; the 03:00
IST session boundary; GTT; catch-up after the app was closed. Use exact decimal
arithmetic for money. Time comes from an injected clock so tests are
deterministic.

Every fill pays brokerage (the trader's plan per segment) and statutory
charges (web openalgo#2496). The rate card and the arithmetic are
`sandbox::charges`, which performs no I/O and is held to a published
calculator's figures (`tests/fixtures/sandbox/charges_reference.json`); a
rate change edits it, with no migration. The charge is taken inside the
fill's own transaction, after the claim and with the trade
(`charge_manager::charge_fill`), out of the available balance into its own
totals: realized P&L and used margin never move with it, so P&L stays gross
and margin reconciliation holds. A new money column on `sandbox_funds` goes
into `FundsRow::money`, which every balance write compares. The sandbox
test harnesses run with charges off (balances to the paisa); a test that
wants them switches them on.

### Risk rules live in one place

When the strategy module and RMS land, stop, target, trailing and aggregate
rules live in one pure Rust module with no I/O: no database, broker, clock or
logging. Every input is an argument and every decision is a return value.
Consumers translate, they do not decide. The web's `test/risk/vectors.json` is
the contract; the Rust core must pass every vector.

**Risk decides every price, in the order it came** (PROD-REL-01). A trailing
stop, a stepped trail and a profit lock depend on the path, not on its
extremes: a peak that raised a stop and the dip that then hit it were lost
when the strategy tick path folded waiting prices to a later, larger peak.
Never fold, sample or drop prices before the risk core has judged them; when
acting is slow, combine the decisions (`strategy::tick_feed::pending`), not
the prices, and never wait on the database where prices are read
(`strategy::tick_context`). Two exceptions: a price the reader misses when
the market-data channel overruns it is skipped, counted and alerted
(`strategy_ticks_missed`), and a run whose settings cannot be read is not
judged until they are (logged, and read again with a backoff).

### An order path decides once, under the lock

Learned by the web from defects that reversed real positions; they apply here
unchanged:

- **Claim under the same lock that checks.** The duplicate check and the claim
  marker are written in one hold, before dispatch. A refused dispatch releases
  the claim.
- **Match a fill to the order it belongs to, not to the leg.**
- **A caller that has already decided the destination says so.** Code exiting a
  position it opened passes `force_live` rather than re-reading the global
  analyzer toggle. Semi-Auto keeps that decision for an order it queues
  (`pending_orders.force_live`), and a Live OpenScript run follows its
  queued order through the Action Center's own record
  (`trading/runner/approval.rs`: bound, rejected or unconfirmed), never by a
  number it does not have (LOG-04; the web follows neither).
- **One request is one decision.** A request that places several orders
  reads analyzer mode and the Semi-Auto queue once, and every order goes
  where that said. An options order's legs and chunks go through
  `order_service::place_admitted`, never `place_order`, so a toggle while
  a contract resolves or a chunk is in flight cannot split it between Live
  and Sandbox, or between the broker and the Action Center (PROD-TR-04;
  the web reads both again for each order).
- A stop whose exit orders were refused leaves the run open and managed.
- **An obligation's order goes only through the session it was opened on**
  (LOG-07, `services::live_owner`). A Live strategy run, OpenScript run,
  scalping stop or order a Live run queued in the Action Center records its
  broker and account; dispatch refuses through any other before sending (a
  definite refusal), behind the broker switch guard. A new Live obligation
  records its owner and checks it at dispatch.
- **An OpenScript order belongs to its destination and its run**
  (NEW-TR-01/03/04, `services::live_owner::Destination`,
  `trading/runner/identity.rs`, `store/identity.rs`). Every row records its
  side, broker and account and the run's incarnation (one
  `openscript_incarnations` row per start, never reused). A run's ledger is
  the rows its destination owns, and a destination needs the broker and
  the account (`services::session_account`: the broker's account id, or,
  where its login names none or only a placeholder, a keyed identity of
  the saved keys, worked out once per session): a session whose account
  cannot be told owns nothing and starts no Live run. Nothing of another broker or account is counted,
  read, cancelled, reconciled or closed through the session connected now
  (the reconciler judges by the session that read the book); a Live row
  from before accounts were recorded belongs to no run. What a deployment
  holds or has working elsewhere is told in the start log, the status and
  Stop's `held_elsewhere`. A page hears only its own incarnation's frames.
  `(incarnation, intent_id)` is unique and every intent of a batch needs its
  own number: a batch sent again is answered from its record before any
  check and never placed twice; a batch runs to its end in a task the
  runner owns (shutdown waits for it) even if the page's request is
  dropped. On the page a lost or unreadable answer is pending, never a
  rejection: nothing new is sent, exits included, the same batch is asked
  about again, and after about a minute the trader is told (run log, Health
  page, the strategy's row).
- **A placement has three outcomes, never two** (`brokers/common/outcome`):
  accepted (an order id), refused (provably never sent, or the broker said
  no), uncertain (sent, and no definite answer: a timeout or a dropped
  connection after sending, a 5xx, an unreadable reply, a success without
  an id). An uncertain placement keeps its claim, its row is `unconfirmed`
  (never `rejected`), and it is never placed again: only the order
  reconciler (`services/order_reconciler`) settles it from the broker's
  order book, by client tag where the adapter tags orders, else by its
  order fields. An adapter that knows more than the transport (a tag, an
  ambiguous reply) returns `AppError::Uncertain`; never `AppError::Broker`
  with "check the order book".
- **An unconfirmed order is found by tag only when the broker reports
  tags** (`Broker::reports_order_tags`); otherwise by its fields and shape,
  and never from a book row whose time cannot be read. An exit whose order
  row cannot be written is not sent.
- **Inside a placement an unmarked error is uncertain.** An adapter marks
  a readable "not placed" with `outcome::refusal` / `refusal_with_status` /
  `definite` (`AppError::Refused`); a refusal after a 5xx in the same
  placement stays uncertain; reads before the send (a quote for market
  protection) go through `outcome::before_send`. See
  `docs/port/order-outcomes.md`.
- **Live never releases an unconfirmed order on absence alone.** The claim
  is held and the trader alerted; it is released by the trader's "not
  placed" action on the Health page, or with corroboration (long absence, no
  matching trade, position unchanged). Sandbox releases on a confirmed
  absence. Owners decide through `AbsenceTracker::judge`.
- **An accepted exit is not a flat position.** Scalping protection stays
  until every exit order has ended and the position book shows flat; a
  retry sends only what is neither filled nor still working (the web clears
  on acceptance; a deliberate departure). A decision is acted on only for
  the stop it was made on: the stop's row and version are checked before
  placing and before clearing.
- **A leg the position book does not show is not flat.** A missing row, an
  unreadable quantity, or a zero row after exits that all ended unfilled
  keeps the stop (and alerts once); exit orders that cannot be saved, or
  were saved in a form that cannot be read back, stop further exits.

## Server build

One crate, two builds (`docs/server-build.md`; install guide
`server/README.md`): the desktop app (default features `desktop`,
`custom-protocol`, `runner-window`) and `openalgo-server`
(`--no-default-features --features server`: `src/headless/`,
`bin/openalgo-server.rs`), packaged by `server/` (the `.deb`, the systemd
unit, the installers), `Dockerfile` and `docker-compose.yaml`.

- **Only `desktop` code may use Tauri.** Tauri, its plugins, `webkit2gtk`,
  `desktop.rs`, `commands/`, `updater.rs` and the ngrok SDK
  (`services::tunnel::ngrok_sdk`; the server's provider is `NoTunnel`) are
  behind `desktop`; CI fails if the server's `cargo tree` has `ngrok`. The
  tunnel's settings and the LAN toggle are switched off on the server
  (`crate::edition::SERVER`: switching the tunnel on is refused, the tunnel
  service reports off, listener and public-address settings answer "set
  by the installer"). Start-up
  (`startup.rs`), services, routes and the runner core compile without it:
  no Tauri type in code both builds reach. What the server must not offer is left out of its build, not
  hidden. CI's `server-build` fails on any window crate in `cargo tree`.
- **A change is done only when both builds pass**: clippy and tests with
  the default features and with `--no-default-features --features server`
  (CI's `rust-test` and `server-build`), and the Server workflow
  (`server.yml`) for a change under `server/`, `Dockerfile` or
  `docker-compose.yaml`. A `#[cfg(feature = ...)]` adds no `#[allow]`.
- **The trusted-proxy rule.** Forwarding headers name a visitor only when
  the socket peer is exactly the `--trusted-proxy` address (nginx on
  loopback natively, the compose network's gateway in Docker) **and** the
  request carries the instance's proxy secret once in
  `X-OpenAlgo-Proxy-Secret` (`ProxySecret`, compared in constant time; the
  secret comes from `--proxy-secret-file`, a systemd credential or a
  compose secret, never the environment or a log). That caller is
  `Source::Proxied(addr)`, never `Lan` or `Local`, and only its
  `X-Forwarded-Proto` counts (`proxied_https`); the same address without
  the secret is `Tunnel`. `serve` refuses a non-loopback `--http` without
  both flags (2026-12-21 audit, M2 and L1). Only the one header
  `--client-ip-header` chooses is read (`x-real-ip`, the default and the
  installed site's, or the last `x-forwarded-for` entry); the other is
  ignored, and a forwarded request without it is `Tunnel`. Any other
  peer's headers are ignored. HTTP and the feed's handshake classify alike
  (`server::source::classify`).
- **"This computer" is `Source::Local`, never an address.** A request
  through nginx from the server itself carries 127.0.0.1. Every check that
  means this computer (the desktop's account setup, `/mcp` with Remote MCP off, remote
  order placement) reads the `Source`, never `ip().is_loopback()` or
  `is_local(ip)`. Behind a trusted proxy (always in `serve`) every
  loopback peer that is not the proven proxy (`127.0.0.2`, `::1`, the
  proxy's address without its secret or forwarding header) is `Tunnel`,
  never `Local` (2026-12-21 audit, M1): on a server a loopback address is
  every program on the host, and in Docker the gateway is every host
  process. Only in-process calls are `Local` there.
- **The server answers as product `desktop`, edition `server`.**
  `/auth/app-info` and the device discovery document keep `"product":
  "desktop"` (the only value OpenAlgo Mobile 0.2.x reads as Desktop) and
  add `"edition"` (`crate::edition::EDITION`); pages tell the builds apart
  by `edition`, never by `product`.
- **The runner's host routes answer only the in-process engine on a
  server.** `EmbeddedHost` reaches `/openscript/runner/host/` through the
  router in process; no socket, nginx included, reaches them.
- **On a server the account is created as on the web, and two-factor
  sign-in is the trader's choice** (maintainer, 2026-12-21: "no 2fa by
  default, user will setup his account once site goes live"; 2026-12-22:
  "cant we have the setup like openalgo web. the user will fill up the
  form for the first time?"). The rules live in one place,
  `security::account_rules` (`AccountRules` on `AppState`): the desktop
  keeps its defaults, and `serve` calls `use_server_rules()` before any
  listener starts. Then:
  - `POST /setup` takes the setup form from a browser at any address while
    no account exists; whoever opens the site first creates it, and then
    setup is closed for good. The check and the creation are one
    transaction (`AuthService::setup`), so two first visitors create one
    account; a form after that spends the source's sign-in budget. The
    installers end with "Open https://<domain>/ now and create your
    OpenAlgo account. Until you do, anyone who opens the site can create
    it." (`docs/security/known-residuals.md` has the trade-off).
  - **Opt-in per instance: the one-time setup link** (`services::
    setup_link`). An instance asks for it while its data folder holds the
    link's record, `setup-link` (`required`; unreadable or untellable
    counts as asking, fail closed), written by `openalgo-server
    setup-link` (installers' `--setup-link`, made before the first start;
    `sudo openalgo-ctl setup-link` any time before the account exists). It
    prints `https://<domain>/setup#<token>` (32 random bytes). The fragment
    never reaches a server or a log; the page moves it into the form and
    out of the address bar (`components/auth/SetupLink.tsx`) and, without
    one, asks `/auth/check-setup` (`needs_setup_link`, server only) whether
    to show the form. Only its SHA-256 is kept (owner only, compared in
    constant time, read at every check), it expires after 7 days, a new
    link replaces the last, and creating the account deletes it. A
    missing, wrong or expired token spends the source's sign-in budget
    like a wrong password. `openalgo-server setup` on the terminal
    (asked, or scripted with `--user`, `--email`, `--password-stdin`)
    stays as the fallback; start fresh and password reset stay
    command-line only (`reset`), never a password in an argument or the
    environment.
  - Two-factor sign-in is off by default, as on the desktop and the web;
    `setup` and `reset` ask (default no). Profile turns it on only through
    `/auth/2fa/enroll` (the current password in that request; a new secret
    each time, kept in the session for 10 minutes, `Cache-Control:
    no-store`) and `/auth/2fa/enroll/confirm` (a code from it), and off
    through `/auth/2fa/off` (password and code)
    (`services::two_factor_service`); each counts against the session's
    own budget and the sign-in budgets. The stored seed never leaves the
    server (`/auth/profile-data` returns none, `/auth/2fa/configure` is
    refused), and an enrollment needs two-factor off first, so a stolen
    session cannot swap the authenticator. A lost phone: `sudo
    openalgo-ctl two-factor off` (the account's password on the terminal).
  A new way to create, reset or sign in to the account reads
  `AccountRules`, never the build.
- **The server opens without a keychain.** `openalgo-server` opens its data
  folder with `startup::server_open_options()` (`OpenOptions::server()`,
  `security::keystore::NoKeyStore`: finds nothing, refuses writes, never
  opens unlocked), so the one-time move of an earlier build's keychain
  keys never starts. The `keyring` crate is optional and enabled by
  `desktop` only; CI's `server-build` fails if `keyring`, `dbus`,
  `secret-service` or `zbus` appear in the server's `cargo tree`
  (`docs/port/no-keychain.md`, "The OpenAlgo server"). New server code that
  opens the folder uses these options, never `OpenOptions::production()`.
- **Flags only.** `openalgo-server` reads no environment variable, needs
  `--data` on every command, and takes no secret as an argument. Installers
  write ports into `/etc/openalgo/<instance>.conf` or the compose
  `command:`, and settings through `openalgo-server config`.
- **Nothing restarts an instance behind the trader's back.** Every start
  locks the vault until sign-in, so the package never restarts one;
  `update.sh` refuses market hours and rolls back what does not come up.

## Security model

Single user, local machine. Whoever controls the OS account controls the app;
the job is to keep secrets off disk in usable form, out of logs, and away from
anything that is not the signed-in user. These are the desktop's rules; where
the server build differs (account setup and reset, how Profile turns on
two-factor sign-in, the keystore), the "Server build" section above says
so.

- **No `.env`, no plaintext secrets on disk, no OS keychain** (maintainer
  decision 2026-10-13, KEY-01, `docs/port/no-keychain.md`). The
  data-encryption key and the API-key pepper are wrapped with
  Argon2id(login password) in the one-row `key_vault` table of `openalgo.db`,
  beside the password hash, on every platform. A copied database is useless
  without the password. A hard-coded or XOR-obfuscated key is not encryption.
- **Unlocked while signed in, wiped at logout.** The keys are in memory from
  a sign-in that issued a session until the logout or the app quitting, then
  dropped and zeroed, with every cache cleared (account setup leaves them
  locked; the setup page sends the trader to sign in). Until
  the trader signs in after a start, and after a logout, `/api/v1` (503, the
  web's envelope), `/mcp`, the feed and the webhooks answer "Sign in to
  OpenAlgo...", broker sessions do not resume, the bots do not run, and
  nothing decrypts. The 03:00 boundary ends sessions as before but does not
  lock: the rule is logout or quit.
- **A password change rewrites the hash and the wrapped keys in one SQLite
  transaction.** A forgotten password is replaced by starting fresh, from the
  desktop window only: new keys; the account, settings and history stay;
  broker keys, the API key and TOTP are set up again. Installs from earlier
  builds move their keys (keychain, `vault.json`, `secrets.dat`) into the
  vault once, at the first sign-in in the desktop window (read, wrap,
  verify, delete), and the keychain is not touched again.
- **A sign-in that did not prove its password tells nothing.** To anyone
  but the desktop window (a browser or program on this computer, another
  device, a tunnel) every failure is the same 401 "Invalid credentials",
  after the same Argon2 work and spending the same budget, whether the name,
  the password or the keys were the problem; while an earlier build's keys
  still have to move, one fixed "sign in in the desktop window" answer. Only
  the desktop window, which shows a per-start proof only the shell hands it
  (`security::window`, the `X-OpenAlgo-Window` header), moves keys and is
  told why keys could not be opened, with the ways out (retry the keychain,
  start fresh).
- Broker credentials and tokens are AES-256-GCM encrypted with associated data
  binding each ciphertext to its row and column.
- **Secrets never leave Rust**, with two exceptions shared with the web. No
  command or endpoint returns a stored broker secret or password after it is
  saved (broker keys come back masked). The OpenAlgo API key and the TOTP
  enrollment seed (with its QR code) are returned to the signed-in session,
  as on the web, because the carried-over API Key page and Profile TOTP tab
  show them; nothing else receives them, and those answers carry
  `Cache-Control: no-store`. Broker OAuth code exchange happens in Rust
  inside the callback handler, which verifies `state`.
- **Every Tauri command and every non-public HTTP route requires the signed-in
  user.** Public routes are the explicit list: `/api/v1/*` (API key), broker
  callbacks (state-verified), webhook endpoints (secret-verified), static
  assets.
- Strict CSP, `withGlobalTauri: false`, devtools off in release builds,
  `shell:allow-open` scoped to http(s).
- API keys are verified through an HMAC index plus Argon2, with the web's
  caches (verified keys 10 hours, invalid keys 5 minutes);
  API-key failures are throttled per network address (never for this
  computer; per key behind a tunnel). Sign-in has the per-address request
  limit plus a failure budget per source (this computer, the tunnel, each
  network address) and account, with a growing delay capped at 5 minutes.
- Logs never contain API keys, tokens, OAuth codes, passwords, TOTP secrets or
  full request bodies of authenticated calls. Wrap secrets in a type whose
  `Debug` is redacted. Release log level is `info`.
- Broker tokens expire around 03:00 IST. The stored session resumes after
  password login until that boundary, then is revoked; the boundary ends
  only what was authenticated before it, so a sign-in made just after it
  survives a late poll. Logout revokes it. The broker session of a crypto
  broker (`catalog::has_daily_boundary`, Delta Exchange and CoinDCX) has no daily boundary
  and its master refreshes when the UTC day turns; the app's own sessions
  expire at the boundary for every broker.

## Resource hygiene (no leaks)

The app is a long-lived process: open all trading day, reconnecting broker
feeds through outages. Anything leaked per request, per tick or per reconnect
accumulates until the process dies. This is the Rust form of the web's
`fd-audit` skill; run through it after any change that touches the items
below, and treat a wave as unfinished until it has been done.

**Descriptors**
- One shared `reqwest::Client` per process (or per broker), every request with
  an explicit timeout. Never a client per call.
- SQLite through the pool; connections returned promptly; never hold one across
  an `.await` on network I/O. DuckDB connections closed on every path.
- WebSocket adapters close the old socket before reconnecting, on the error
  path and in retry loops, with capped backoff.
- Every spawned tokio task is owned: a `JoinHandle` or `JoinSet` kept and
  aborted on shutdown, disconnect or broker logout. No fire-and-forget loops.
- Listeners are shut down gracefully on app exit and on port change.

**Memory**
- Every cache has a bound and an expiry. A `HashMap` keyed by symbol, order id,
  request id or client is unbounded unless something evicts it.
- Every subscription has a matching removal that also runs on the error path:
  bus subscribers, Socket.IO rooms, feed subscriptions per client, per-symbol
  registries.
- Channels are bounded. `broadcast` receivers handle `Lagged` instead of
  silently growing or dying.
- Do not retain large payloads (master contract, history, option chains)
  beyond the request that built them.
- On Linux the resident set includes memory glibc keeps after the app
  freed it. Before calling growth a leak, read the endurance run's parts
  (`perf::endurance`: code pages, glibc in use and held free, SQLite's
  cache): over 180 minutes the in-use heap stayed flat while held-free
  memory climbed. `services::heap` gives whole free pages back once a
  minute (about 1 ms each); the resident set still climbs about 2.6 MiB
  an hour after it (3.8 before) with the in-use heap flat, so a longer
  run has to say whether that settles.

**Measure, do not just read.** For a suspected leak, drive the path 100+ times
and sample descriptors (`lsof -p <pid> | wc -l`) and RSS (`ps -o rss= -p <pid>`)
before and after. A flat count is proof; a plateau is a cache filling; a line is
a leak. Report a leak with file, line, the exit path that misses the release,
and what bounds it, before fixing.

## Scope decisions

In scope: everything OpenAlgo web offers, including the `/trading` charting
terminal, scalping, the strategy module and RMS, options tools, Historify,
Action Center, Playground, API key management, logs, monitoring, sandbox, all
brokers, MCP.

Out of scope, by the maintainer's decision (2026-10-03), so the desktop needs
no Python runtime:

- Python Strategy Host (`/python`)
- pandas-based backtesters: Portfolio Backtester, SIP Backtester, Portfolio
  Analyzer

Flow (`/flow`) was on this list until 2026-10-29; it is in the desktop from
1.0.5 (see Decided).

**Removed from this version** (maintainer, 2026-10-12): the Python Strategy
Host. No code for it ships, and nothing in the UI leads to it: no route,
navigation or menu entry, Admin card, Telegram command. `/python` is an
unknown page (the app's 404 page) and its API paths are the JSON 404.

Decided:

- **Flow is native Rust, in the desktop from 1.0.5** (maintainer,
  2026-10-29). Parity with the web's `/flow`: the editor, every node type,
  the workflow validator, the scheduler, the price and order-update monitors,
  webhooks and the import format (`docs/prompt/flow-import-format.md`), plus
  the Agent's Flow tools (`flow_gen`) and the `flow-builder` skill. The
  backend is `src-tauri/src/flow/` (start at its `mod.rs`): nodes reach
  OpenAlgo through the in-process `/api/v1` path the Agent and MCP use, so
  analyzer mode and Semi-Auto apply. The session routes are under
  `/flow/api/`; the public webhook `/flow/webhook/<token>[/<symbol>]` is
  secret-verified, rate limited and reachable through the tunnel. The
  frontend is the web's, carried over by diff (`src/**/flow*`; desktop-only
  glue in `src/components/desktop/Flow*`, `src/lib/desktopFlow.ts` and
  `src/api/flowDesktop.ts`). The
  Indicator node runs on `oa_core`, the Rust core of the openalgo library
  that `agent/indicators` already uses (the same 128 indicators as the web's
  `openalgo.ta`), so Flow needs no Python; Flow's port of the web's
  `services/indicator_service.py` (nested series, the fixed-length tail,
  bar offsets) is `flow/indicator_service/`, a different dispatcher from
  the Agent's. Where the desktop departs from the web (IST everywhere,
  schedules only while the app is open, a webhook secret always required,
  no stored API key, the httpRequest guard), the import format says so in
  sentences starting **Desktop**, and the user guide's chapter 21 for
  traders.
- **OpenScript** runs on the existing TypeScript engine (`openalgo-script`).
  Backtests already run in a Web Worker. Live runs use the same engine in a
  hidden Tauri window: the app reads new bars every 10 s (`bar_poll`) and
  passes them, with order frames, through the run's inbox, so backtest and
  live cannot drift. The server build has no window: the same bundle runs
  in QuickJS inside the process (`trading/runner/embedded`, `rquickjs`
  pinned; maintainer, 2026-12-18), a runtime and a thread per run with
  memory and time limits, and the openscript conformance suite runs through
  it in CI.
  No Rust OpenScript engine until a cross-engine conformance corpus exists.
- **MCP** is native Rust (`rmcp`): one tool registry mapping to services, served
  over stdio (the app binary with an `mcp` subcommand) and streamable HTTP at
  `/mcp`. Tool names, descriptions and input schemas match the web's MCP server
  and are pinned by a contract test. Full OAuth for remote connectors comes
  later; first version uses a scoped token from the API key page.

- **Telegram and WhatsApp are native Rust** (maintainer decision
  2026-10-07), so they too need no Python runtime:
  - Telegram: the Bot API over the shared HTTP client, same commands (less
    the Python Strategy Host's `/stoppython`), alerts and analytics as the
    web's `python-telegram-bot` service.
  - WhatsApp: depends directly on `marketcalls/whatsapp-rust` (MIT), the Rust
    crate that the web's `wars` package wraps with PyO3. Same pairing (QR and
    pair code), session export/import as an encrypted blob, alerts and bot
    commands as the web. The web's notes on `wars` threading do not apply.
- **Agent: back in 1.0.4** (maintainer, 2026-10-27), at parity with the
  web's `/agent`, `/agent/config`, the `/trading` Assistant panel and voice.
  A native Rust Agent with no Python runtime and no agent framework:
  `src-tauri/src/agent/` (start at its `mod.rs`), genai 0.7.1 for the
  providers over the Agent's own reqwest 0.13 client (rustls on ring), our
  own run loop (`agent/run`), which owns pause for approval and resume.
  Tools mirror the web's agent tools (names, arguments, descriptions,
  surfaces, approval list) and reach OpenAlgo through the in-process
  `/api/v1` path MCP uses (`agent/tools/service.rs`). The stream frames and
  the system prompt are pinned byte for byte against fixtures recorded from
  the web (`scripts/agent/`). The Flow tools (`flow_gen`: `validate_flow`,
  `save_flow`, chat only) and the `flow-builder` skill ship with Flow in
  1.0.5; Python strategy generation (`strategy_gen`) stays out.
  - **A model that passes its Test can still fail every chat turn.** The
    Test sends no tools (as the web's does), and OpenAI refuses tools on
    Chat Completions while a GPT-5.4 or later model reasons, which it does
    by default. LiteLLM bridges such a request to the Responses API, so the
    desktop routes it there too (`providers::target::request_adapter`).
    Check a provider change with a chat turn that calls a tool, not only
    with Test.
  - **genai treats a tool by its name, not only its type.** Its Anthropic
    and OpenAI Responses adapters sent any tool named `web_search` as the
    provider's own paid search and dropped our schema, so the Agent's search
    left the trader's provider and the web-search boundary. Patched in the
    vendored crate (`vendor/genai-0.7.1/VENDORED.md`, change 3). After a
    genai upgrade, rerun `agent::run::tests::a_tool_named_web_search_is_sent_as_ours`
    and its `web_fetch` twin (Anthropic has a server tool of that name too)
    and check the request body a provider receives, not only the reply.

## Testing

Testing is a deliverable, not a final pass. A change is done when its tests
are in the same commit.

- **Rust unit tests** for every broker mapping, using recorded broker payloads
  as fixtures; every service against a mock `Broker`; property tests (proptest)
  for symbol parsing and sandbox netting invariants.
- **HTTP contract tests** against the axum server using the golden fixtures:
  same request in, same status and body shape out.
- **WebSocket protocol tests** with a real client against the 8765 server,
  replaying the recorded transcripts.
- **Migration tests** on populated databases, not only empty ones.
- **Web suites re-targeted**: the web's API-level tests that only speak HTTP are
  run against the desktop on the development port.
- **Frontend**: Vitest unit and component tests carried over from the web with
  the pages, axe accessibility tests, Playwright end-to-end.
- **CI** runs all of it on Linux x64, Linux ARM64, macOS and Windows x64,
  and the Rust tests on Windows ARM64 too, with coverage reported. `cargo fmt --check`, `cargo clippy -D warnings`,
  `biome check`, React Doctor and the code-health gate must be clean.

The maintainer's live OpenAlgo web instance can be used to record new fixtures.
Never commit an API key, account id or email into a fixture; use the
`<APIKEY>`, `<USER_ID>`, `<EMAIL>` placeholders.

## Conventions

- **Rust**: `cargo fmt`, `cargo clippy -- -D warnings`. `tracing` for logs;
  errors logged with context once, at the boundary that handles them. No
  `unwrap()` or `expect()` on runtime data paths. Business logic in services.
  Size, structure and dead-code rules are in Code health.
- **TypeScript/React**: Biome, functional components with hooks, PascalCase
  component files, TanStack Query for server state. Keep files close to their
  web originals so future web changes can be carried over by diff.
- **Every message a user reads is written for a trader, not a developer.** Name
  the cause and the next action. Never show a status code, exception, protocol
  term or endpoint; the technical detail goes to the log.
- **Vocabulary**: "sandbox mode" and "analyzer mode", never "paper trading" or
  "virtual trading". Never "arm", "armed" or "arming" where a trader reads it:
  an alert is Active or Stopped, a destination is Live or Sandbox.
- **No icons or emojis anywhere**: source, comments, logs, commits, PRs,
  changelogs, release notes.
- **Commits**: Conventional Commits (`feat:`, `fix:`, `docs:`, `refactor:`,
  `test:`, `chore:`, `ci:`). Commit and push to GitHub at every checkpoint
  where a module builds with its tests green; nobody else uses this repo yet.
- **Schema changes ship as numbered, idempotent migrations** that check before
  altering, never clobber a user-customised value, and backfill from existing
  data rather than a default.
- **Adding a page**: the route in the frontend router, the same path served by
  the Rust server's SPA fallback, and the navigation entry, in one change.
- **/trading is a full-screen terminal**, as on the web: no app navbar there.
  The navbar and the terminal's toolbar both render
  `src/components/layout/AccountControls.tsx` (broker, Live or Analyze, mode
  switch, theme, profile menu); never fork that logic into the terminal. Every
  toolbar and rail glyph comes from the chart engine through the generated
  `src/lib/trading/chromeIcons.ts` and `drawingToolMetadata.ts` and
  `src/lib/trading/glyphs.tsx`.
- **Bumping `openalgo-charts` is one change** with the `chart-indicator`
  skill and the generated glyph modules. Pin the exact version in
  `package.json` and the lockfile, then run
  `node .claude/skills/chart-indicator/generate-api-index.mjs`,
  `node .claude/skills/chart-indicator/coverage.mjs` (must print COVERAGE
  COMPLETE), `node scripts/generate-drawing-tools.mjs` and
  `node scripts/generate-chrome-icons.mjs` (each takes `--check`), update the
  skill's prose from the upstream changelog (SKILL.md's recent changes and
  the pin in its desktop section, the table in `reference/api.md`), and run
  `npx tsc -b` so the desktop-only chart code is checked against the new
  build. A version the new library writes (chart state, drawings,
  timeframes) goes into `src-tauri/tests/fixtures/chart_sync/versions.json`
  and the constants in `trading/chart_sync/mod.rs` in the same change: the
  page's Vitest pins the file to the library, a Rust test pins the server
  to the file. Never edit the two generated files by hand and never run a
  formatter over them: `biome.json` leaves them out, because `--check`
  compares the generator's exact output and a reformatted file fails it.

## Code health

Strict, by the maintainer's decision (2026-10-15). Code here is read far more
often than it is written, by the next agent and by the maintainer, so every
change leaves the code at least as easy to read, change and test as it found
it. A change that works but breaks a rule below is not done.

**Enforced by CI**: the `code-health` job, required by `ci-ok`, runs
`scripts/ci/code_health.py`; clippy lints in `src-tauri/src/lib.rs` cover the
last row.

| Rule | Limit |
| --- | --- |
| A Rust file | 1,000 lines of non-test code |
| A Rust function | 100 lines; 60 in an HTTP route or a Tauri command |
| Database access in an HTTP route or a Tauri command | none: call a service |
| `#[allow(..)]` or `#[expect(..)]` in production code | no new one |
| A `pub fn` that nothing calls | none |
| A desktop frontend file | 1,000 lines; files ported from the web are exempt |
| `unwrap`, `expect`, `todo!`, `dbg!`, `println!`, `eprintln!` in production code | none |

Whatever was over a limit when the gate started is listed in
`.github/code-health-baseline.json` with its size then. The list is a ratchet:

- **Nothing new joins it.** A change that would put something new over a
  limit restructures first.
- **A listed item may shrink, and the shrink is written back**: run
  `python3 scripts/ci/code_health.py --update` and commit the lowered
  baseline in the same change. CI fails until you do, so an improvement
  cannot be undone.
- **A listed item may only shrink.** The code-health pass is done
  (2026-10-16): what stays listed is generated code, an allow kept on purpose
  with its reason, or a frontend file carried over from the web (exempt, so it
  can follow the web). A pull request that cannot avoid growing a listed item
  needs the maintainer's `code-health-exception` label. Put new code in a new
  submodule or helper instead of growing a listed file or function.
- **Only the maintainer adds or raises an entry**, with the
  `code-health-exception` label on the pull request; CI refuses it
  otherwise. Edit the baseline by hand only to move an entry whose file or
  function was renamed. `--init` is for the maintainer.
- On a merge conflict in the baseline, take either side and rerun `--update`.

**Also required, and checked in review:**

- **Thin handlers.** An HTTP handler or Tauri command parses the request,
  calls one service function and shapes the reply. Locks, choices between
  outcomes and sequences of calls are service code.
- **One place for one thing.** Search before writing a helper. The second
  copy of a piece of logic or a constant becomes a shared one.
- **Split by responsibility**, not by line count: a module directory
  (`foo/mod.rs` plus `foo/orders.rs`, `foo/feed.rs`) whose short `mod.rs` says
  what lives where. A long function becomes named steps that read as the
  algorithm.
- **No dead code.** Delete what nothing calls in the change that removes its
  last caller. Make an item `pub(crate)` unless an integration test or the
  binary needs it, so the compiler reports it when it goes unused.
- **A parameter struct or a boxed error**, not a `too_many_arguments` or
  `result_large_err` suppression. Fix an existing suppression when you touch
  its function.
- **Names and comments are for the reader.** A name says what the thing is in
  trading terms. A comment says why: the web behaviour it mirrors, the defect
  it prevents, the invariant it holds. It does not narrate the next line.
- **A refactor is its own commit** (`refactor:`, no behaviour change), so
  review and `git bisect` stay readable. Do not restructure files that other
  open pull requests are changing; wait until they merge.
- **Files ported from the web keep the web's shape**, size included, so web
  changes still carry over by diff (see Conventions). Desktop additions to a
  ported file go in a separate component or module.

**Every review checks structure as well as correctness**: an agent's own pass
before marking a pull request ready, and any independent review. Is the new
code where it belongs? Does it duplicate something? Is anything left unused?
Would the next reader understand it without the pull request description? A
"yes, but" is fixed before merge.

## Known pitfalls for agents

Each of these cost real time while building the desktop. They are recorded
here so they are not rediscovered. When a new one is found, add it here in the
same commit as its fix.

### The maintainer's machine is shared

- OpenAlgo web runs on 5000 and 8765 on the same Mac, so development uses 5500
  and 8766, and nothing an agent starts may bind 5000 or 8765.
- **Never run the app binary, in any mode or subcommand, against the real data
  folder** (`~/Library/Application Support/com.openalgo.desktop` on macOS). A
  stray run migrates the maintainer's database and once left a Historify log
  that stopped the app from starting. Use the `dev_server` example (temporary
  data folder, in-memory keystore) or a test harness with a temporary folder.
- A test that starts a listener pins its ports first
  (`AppState::pin_listener_ports`, port 0 for an ephemeral one): in a debug
  build every settings reload puts the development ports 5500 and 8766
  back, whatever the test wrote to the settings.
- Only one process can hold 5500 or 8766. An "OpenAlgo could not start, port
  in use" dialog means a dev server or a test child is still running: find it
  with `lsof -nP -iTCP:5500 -sTCP:LISTEN` before anything else.
- Restarting `dev_server` wipes its accounts. A browser tab left open across a
  restart still believes it is signed in and shows empty states such as "No
  API key generated"; reload it.
- Never `pkill` by pattern: it kills other agents' test runs. Stop a process by
  the PID you started or checked.
- `vite` and `vite preview` proxy the server's paths to `OPENALGO_DEV_BACKEND`,
  by default `127.0.0.1:5500`, the development app. The Playwright suite
  points that proxy at a closed port (`playwright.config.ts`, `webServer.env`)
  because it assumes no backend; anything else that starts Vite without a
  backend sets `OPENALGO_DEV_BACKEND` the same way. `scripts/ci/launch_smoke.py`
  starts a release build on 5000 and 8765 and refuses to run outside CI.
- The web repo is read-only. Read upstream changes with `gh api` or `git log`
  in the existing checkout; never pull, check out or edit there.

### One shared build folder

All worktrees share `src-tauri/target` (`CARGO_TARGET_DIR`) to save disk, so
`target/debug/openalgo-desktop` may be another checkout's build at any moment.
A test that runs the binary must give it an empty environment, a temporary
home and data folder and ephemeral ports, hold it in a guard that kills and
reaps it, and stop it if it starts the full app. The `mcp` subcommand is a thin
forwarder and must never open the data folder or a listener.

The build Mac is a MacBook Air (M1, 8 cores) with 8 GB of RAM (2026-12-15).
One rustc of the crate's lib tests peaks near 8 GB, so memory is the tight
limit. With `CARGO_BUILD_JOBS=4`, cargo compiled the lib test, the `it` test
and the binary side by side; swap filled and a 10-minute compile took 3.5
hours. The build lane (`.lane/cargo-lane.sh`) therefore sets
`CARGO_BUILD_JOBS=2`. Up to four agents may work at a time, with one cargo
command at a time; iterate with filtered test runs and run the full suite
once before pushing. A compile that runs past 30 minutes is thrashing: stop
that rustc by its PID, never with `pkill`. Before you plan a build, check
`sysctl vm.swapusage`, and mention to the maintainer which apps hold memory. Only one of them builds
at any moment, whatever the RAM: two worktrees building the crate in the
shared target folder overwrite each other's build-script output, so each
forces the other's library to recompile and both test runs stretch past an
hour. Let one agent hold the build lane while the others write code, then
swap. The disk (228 GB, about 21 GB free on 2026-12-15) is the other
limit: every worktree path that builds adds its own copy of the crate's
artefacts to the shared folder, so more agents means less free disk.

The shared folder grows past 30 GB. When free disk drops below about 8 GB
and no build is running (`pgrep -fl 'cargo|rustc'` is empty), delete
`target/debug/deps` and `build` entries older than the current session and
`incremental`; never the whole folder. Never delete anything under a running
build: removing `incremental` fails it with `failed to move dependency graph`,
and removing a `deps` entry it links against fails the link. If disk is
critical while builds run, remove only per-crate `incremental/*` folders
untouched for hours. `incremental` alone reached 20 GB in three days and took
the disk to zero on 2026-10-15, when every command failed, the agent tools'
own output files included. The build lane now deletes it whenever free space
is under 10 GB, while it holds the lane and so no other cargo runs.

Cargo hashes this crate's build-script output (`target/debug/build/
openalgo-desktop-<hash>/out`, the Tauri capabilities that
`generate_context!` embeds) without the checkout path, so all worktrees share
it, and its `rerun-if-changed` names whichever worktree ran it last. A
worktree on an older base then leaves capabilities another does not match: a
build or the doc tests fail with `capability with identifier <name> not
found` although the file is there. Deleting that unit's
`.fingerprint/openalgo-desktop-<hash>/run-build-script-*` (the hash whose
`build/.../output` names another worktree) and rebuilding at once fixes it
until the older worktree builds again; the lasting fix is rebasing that
worktree onto master. CI builds fresh and is unaffected.

### Builds and CI

- The toolchain is pinned in `rust-toolchain.toml`. A newer clippy fails CI on
  lints the pinned one does not have; bumping the toolchain means fixing those
  lints in the same change.
- A crate used under `cfg(unix)` or one OS needs a matching
  `[target.'cfg(..)'.dependencies]` or `dev-dependencies` entry. `libc` was
  declared for macOS only and broke Linux clippy of the test helpers. A green
  run on the Mac proves nothing for Linux or Windows; CI is the check.
- The interface is embedded with `#[folder = "../dist"]`, relative to the crate.
  `$CARGO_MANIFEST_DIR` in that path is taken literally. Debug builds read
  `dist/` from disk at runtime. CI's Rust jobs use a stand-in page
  (`<!doctype html><title>ci</title>`), so a test may only assume the doctype.
- Windows: a child process needs `SystemRoot` in its environment; DuckDB holds
  an exclusive lock, so open database files cannot be copied in a test;
  timers are coarse.
- Windows: the C++ of the bundled DuckDB links MSVCP140.dll, the Visual C++
  runtime, unless the C runtime is static; Tauri makes only vcruntime
  static. 1.0.0 did not start on PCs without it, and CI's runners have it
  installed, so the app starting in CI proves nothing.
  `.cargo/config.toml` sets `+crt-static` for MSVC; a `RUSTFLAGS` variable
  replaces it, so a Windows job that sets one repeats the flag; and
  `scripts/ci/check_windows_dlls.py` refuses a binary that needs a DLL
  Windows does not ship.
- **Windows ARM64** (aarch64-pc-windows-msvc, from 1.0.12):
  - ring compiles its C with plain `clang` on this target (its build.rs
    switches any compiler that is not clang). The runner image lists LLVM,
    and `.github/actions/clang-for-ring` fails an ARM64 build before it
    compiles when clang is not on PATH. Never set `CC` or `CXX` to clang: libduckdb-sys passes MSVC's
    `/EHsc` on every MSVC target, which clang refuses (a test pins that no
    workflow sets them).
  - Windows on ARM runs an x64 app under emulation, so an x64 binary in the
    ARM64 setup would install, start and sign in.
    `check_windows_dlls.py --machine` (mandatory) is the only check that
    tells the two apart; each caller names the processor of what it built
    or installed, never the runner's.
  - `rust-test-windows-arm` sets RUSTFLAGS, so it repeats `+crt-static`
    like every Windows job that sets one. Its cargo steps are rust-test's
    copied word for word, the doc tests aside, and
    `test_release_workflow.py` fails when they drift: change both.
  - The update plugin's `{os}-{arch}` key is the architecture the app was
    compiled for, so an x64 copy on an ARM PC keeps updating to x64. Only
    the trader moves it, by running the `_arm64-setup.exe`.
  - The ARM64 NSIS setup has no architecture check of its own, and it
    shares the x64 one's uninstall entry and install folder, so on an x64
    PC it replaces a working x64 app with one that cannot start (the data
    stays). A check has to run in `.onInit` (a forked installer template,
    passed to the ARM64 build only); `NSIS_HOOK_PREINSTALL` runs after the
    reinstall page may already have uninstalled the x64 app.
  - The ARM64 jobs save no Rust cache (the repository's 10 GB budget is
    full), so every run is cold; their timeouts allow for that.
- Windows: `sync_all` on a file opened read-only (`File::open(p)?.sync_all()`)
  fails with "Access is denied": the flush needs a handle opened for writing.
  The first REL-02 backup passed on macOS and Linux and failed every backup on
  Windows this way.
- Windows: a file that is open cannot be replaced or removed (os error 32).
  An `AppState::open` that failed can leave an r2d2 pool thread opening a
  connection for a moment after it returned, so `db::upgrade`'s restore
  retries a replace or removal for up to ten seconds while the file is in
  use.
- Tests run unoptimized, where one Argon2 run costs about 0.5 s instead of
  30 ms. `every_way_to_create_a_broker_session_refuses_a_forged_attempt`,
  which creates an account 31 times, took 175 to 300 s on the Windows runner
  and was killed at nextest's five-minute limit, so `argon2`, `blake2` and
  `zeroize` are built optimized in the dev profile. Do not remove those
  overrides; raise a slow test's timeout only after finding what it spends
  the time on.
- Third-party actions are pinned to commit SHAs and Dependabot updates them.
  CodeQL skips test code through `.github/codeql/codeql-config.yml`.
- A release ships the bundles CI's `tauri-build` made for the tagged commit
  (the install smoke starts some of them, not all: `docs/release/release-workflow.md`
  lists which), and only signs their update bundles;
  it does not build again (`docs/release/release-workflow.md`). So
  `tauri-build` builds as the release did: `updater-artifacts.conf.json`
  with `--no-sign` (unsigned update bundles; no CI run ever holds the key,
  a test pins it) and `release-checks.conf.json` (the check before
  bundling), and the steps named in `scripts/ci/release_bundles.py`
  (`TAURI_BUILD_STEPS`) keep their names. Never put `createUpdaterArtifacts`
  in `tauri.conf.json`: a local bundle build has no signing key and fails
  without one. The update plugin's own commands are granted to no page (a
  test pins it): pages reach updates through `/api/update/*` and the
  `restart_to_update` command. `docs/release/updates.md` has the whole
  chain.
- `tauri` gets its `test` feature off Windows (the mock runtime the updater
  tests drive the real plugin with) through the crate's own `tauri-mock`
  feature (`tauri?/test`), turned on by a dev-dependency of the crate on
  itself, never a dev-dependency on `tauri`: with `desktop` off it adds
  nothing, so the server build's tests link no Tauri and need no GTK.
  `clippy --all-targets` and the test builds compile `tauri` a second time.
  Not on Windows: an app built on the mock runtime links window code that
  needs the common-controls v6 manifest, and a test executable without it
  fails to load (`0xc0000139`, STATUS_ENTRYPOINT_NOT_FOUND).
- **A Tauri plugin anchors a scope rule itself.** The shell plugin compiles
  `plugins.shell.open` as `^{rule}$`, so the rule written `^https?://`
  became `^^https?://$`, matched no real address, and every link the app
  opens in the browser (the ChatGPT sign-in page, the update notice's
  release page) failed silently through 1.0.3. Write the rule unanchored
  (`https?://\S+`); `commands/open_link_tests.rs` pins it. A link that
  "does nothing" in the window is this kind of refusal: the page swallows
  the error.
- **A job GitHub cancels for want of a runner is re-run alone, never the
  whole run.** macOS arm64 runners run short of capacity: on 2026-12-17 the
  1.0.13 run's macOS test and Intel Mac build were cancelled four times
  with zero steps ("The job was not acquired by Runner of type hosted even
  after multiple attempts"). That is not a failing test. Once the run has
  completed (GitHub allows nothing earlier), `gh run rerun <id> --failed`
  runs only the failed and cancelled jobs and the jobs that need them
  (install smoke, native E2E, `ci-ok`); every job that passed keeps its
  result, the Windows and Linux tests and bundles included. The new
  attempt lists those kept jobs with their original times, and the
  release takes its bundles from that attempt as they are
  (`scripts/ci/release_bundles.py`, `attempt_jobs`), so nothing is built
  again. Never "Re-run all jobs" and never push an empty commit for a
  runner cancellation: either one repeats hours of Windows tests.
  `ci-runner-retry.yml` does the same re-run on its own when it can.
  Master runs never cancel each other (`ci.yml` `concurrency`), so a newer
  push waits behind an older run; cancel a superseded run with
  `gh run cancel` if it holds the queue.

### Tests that pass locally and fail in CI

Every flaky test found so far was a race, not a slow machine:

- **Wait on the event, not on a sleep.** Await the task handle or a completion
  signal, or poll the observable condition with a bound. Retry only a status
  the API documents as retryable (a strategy leg exit answers 409 "retry once
  it fills" until the sandbox entry fills).
- **Fix the product when the race is real.** A Historify retry was claimed
  after its first `.await`, so two concurrent retries both ran; the fix
  claimed it before the await.
- A test on a paused tokio clock that opens a real connection can see a
  timer (the connect timeout) fire while the real connect is still pending:
  the clock jumps whenever the runtime is idle. Pause once the connection
  is open (`a_broker_that_never_answers_times_out`).
- Rate-limit and expiry tests use the limiter's pinnable clock, not the wall
  clock.
- Descriptor checks account for database pool growth: r2d2 refills `min_idle`
  and each SQLite connection holds two descriptors (database and WAL).
- **CPU-heavy work on the blocking pool can starve the runtime.** Sixteen
  log reports built at once took every core of a three-core macOS runner,
  and the runtime thread waited up to 0.55 s for one; they now take turns
  (`AppState::report`). `CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="taskpolicy
  -b"` runs a test binary on a Mac's efficiency cores, which reproduces a
  small runner locally.
- A test that fails about one run in five is a bug. Run a suspect test 10 to
  30 times before calling it fixed.
- A SQLite store is closed when its `-wal` and `-shm` are gone: the last
  connection checkpoints the database and removes them. Background work can
  still hold a connection when `AppState::shutdown` has returned, and on
  Windows `logs.db-wal` and `-shm` vanished between a test's "before" and
  "after" listings of the data folder. A test that compares a folder waits
  for those files to go first (`data_upgrade::closed_and_checkpointed`);
  it never leaves them out of the comparison.
- Every `AppState` runs the order reconciler's task (a pass every 5 s while
  an owner holds an open order, and at once on a broker session change or a
  lost order fact). A test that counts order-book reads, or needs a gap to
  stay open, makes the book read fail until it has asserted, or drives
  `ctx.reconciler.pass()` itself.
- A `runtime_stall` bound that fails only on a loaded runner can be product
  work split into many small holds: the latency export formatted each
  1,000-row page on the async worker, 17 ms at a time and 3.5 s in all, and
  a loaded runner stretched one page past 200 ms. Format with the read on
  the blocking pool, and assert the total with `runtime_busy` as well as
  the worst gap.
- One `cargo test` process running many tests reached macOS's limit of
  2048 threads per process, and r2d2's thread pool failed with WouldBlock
  (55 failures in the full `--lib` run on 2026-10-23; 21 in `server::`
  alone, which climbed steadily to 2,048 even one test at a time). Every
  app context a test built the HTTP app on stayed alive after the test:
  the Socket.IO layer held the context strongly while the context held the
  layer's handle, a cycle that kept its databases and their 13 threads.
  The layer now holds it weakly (`server::socketio::layer`), and a pool's
  worker threads end with the pool (`db::sqlite::workers`; r2d2's own
  stayed until the pool's next 30 s reaper run). `server::` then passes
  with the process peaking at 514 threads and falling back (CI flake e,
  `tests/it/pool_threads.rs`). Never hold the app strongly in something
  the app holds. CI is not affected (nextest runs one process per test);
  run the full suite locally as CI does: `cargo nextest run --locked
  --all-targets --config-file ../.github/nextest.toml --profile ci`, then
  `cargo test --locked --doc`.
- A `runtime_stall` gap far above the measured work's own polls
  (`runtime_busy`) is not that work: the report pages' test saw the timer
  374 ms late on a macOS runner while all sixteen requests' polls took
  11.8 ms, because the runner did not run the idle runtime thread again in
  time. Instrument before blaming the code (each request's `runtime_busy`;
  whether the thread was idle in the gap). Where the operating system is the
  remainder, bound the test with `on_watched_runtime` and
  `IdleLog::longest_hold`, the longest the runtime thread ran without going
  idle, instead of raising the bound. A long `longest_hold` splits on Linux
  by reading `/proc/thread-self/schedstat` (time on the CPU, time in the run
  queue) at each park and unpark: the rest of the hold is the thread asleep
  in a blocking call. The scalping reconcile test's 334 ms hold was 1 ms on
  the CPU, 23 ms in the run queue and the rest two fsyncs on the runtime
  (probe run 45777568703).
- A synchronous database call on the runtime waits for a free pooled
  connection for as long as other requests' blocking reads hold the pool.
  The strategy pages and `/api/v1/strategy` looked their strategy up that
  way (one request alone 114 and 173 ms on macOS runners, 201 ms under
  llvm-cov); they read it off the runtime now
  (`StrategyModule::owned_strategy`). A runtime test counts the pooled
  connections taken on its runtime thread (`db::sqlite::checkouts`, as
  `polled_reads` does) as well as bounding the hold: the count fails on
  every run, the bound only when the wait happened to be long.
- Opening a store waits for its first connection while it is being
  opened, up to two minutes, and fails at once with SQLite's reason when
  it cannot open (`db::sqlite::build_pool`). A macOS runner once slowed
  every running test 5-8 times for 10-16 s at the same instants, and the
  10 s checkout deadline failed `AppState::open` with `Pool(Error(None))`:
  the connection was still opening, nothing had failed.
- macOS examines a freshly linked binary the first time it runs, before
  `main`: `openalgo-desktop mcp --help` took 9.0 s on a loaded Mac right
  after linking and 0.5-1 s after that. A test that runs the binary
  bounds that first run on its own (`mcp_subcommand::FIRST_RUN`), and
  keeps its short waits for what the binary itself does.
- An `/api/v1` call with a key no cache knows yet (the first after a start,
  a sign-out, a new key or a broker session change) verifies it: an index
  query, one Argon2 run and a `last_used_at` write. Inline in
  `api_v1::authorize` that held the runtime for 30-45 ms on an M1 and about
  200 ms on a loaded macOS runner, where only the bot statistics' test
  failed (run 39737924664). `authorize` is async and checks such a key on
  the blocking pool (`ApiKeyService::check_off_runtime`); `polled_reads`
  counts Argon2 runs on the runtime thread (`hashing::argon2_runs`). A
  runtime test that starts its clock right after `H::new()` also times the
  app starting (the first passes of its background tasks): start it after
  `IdleLog::until_idle`.
- Work that holds the app on the blocking pool goes through
  `AppState::blocking` or `AppState::off_runtime`, not
  `tokio::task::spawn_blocking` with a clone of the app: aborting the task
  that awaits such work does not end it, and `AppState::shutdown` waits
  only for the work those two track. The Agent's first pass at start
  outlived shutdown that way under a loaded test run (`Arc::strong_count`
  2 after shutdown in
  `upgrade_from_previous_build_keeps_every_secret_readable`). Some HTTP
  handlers still call `spawn_blocking` themselves; move one over when
  touching it.
- A risk owner reads and writes the database on the blocking pool and
  never under the lock guarding its state (PROD-REL-02): the scalping
  stops' sync read them on the runtime under the monitor's lock, the
  monitor saved exit orders under it, and the order reconciler asked its
  owners about their saved rows on the runtime every pass, so a pool with
  no free connection held the runtime that judges the ticks for the whole
  wait. A leg's exit orders are changed and saved in turn under that leg's
  writer lock (`RiskMonitor::update_attempt`), never the monitor's. A read
  made outside the lock can be overtaken: install it only if nothing
  changed the state meanwhile (`RiskMonitor::install` reads again after a
  clear), and never over newer state (a held leg keeps the trail it moved).
- The loop that judges a risk owner's ticks never waits for the database:
  the scalping consumer ran its sync inside the loop and awaited each
  trailed stop's save, so a read or write waiting for the database stopped
  every leg being judged and the tick channel skipped prices. A sync runs
  beside the ticks (`scalping/monitor/consumer.rs`) and a trail is saved by
  a task of its own (`scalping/monitor/writes.rs`; tests wait for it with
  `RiskMonitor::wait_idle`); a read that fails is tried again with a capped
  backoff, and the trader is told when it keeps failing (a stop saved
  meanwhile is not watched yet). Nor does a sync wait for the feed: asking
  for a contract can take 45 s, so `scalping/monitor/watch.rs` asks beside
  it, again while the feed refuses, once the instrument list is loaded
  after a sign-in, and when a reconnect lost the contract, and tells the
  trader when a stop stays without prices.
- A write read from memory names the row and version it was read from. A
  trail save that waited for the database put the old level over the stop
  the trader had just moved (`scalping::store::write_trail`).
- The order reconciler asks every owner which of a book's orders are
  already theirs once per read, on the blocking pool
  (`BookSnapshot::owned_by`), and matching reads that from memory; an owner
  that binds an order in the pass claims it on the book
  (`BookSnapshot::claim`), so a later owner cannot bind it too. An owner's
  read that fails is never "nothing": unknown holding counts as yes, and an
  owner that could not read its own orders answers an error, so the gap
  stays open.
- The strategies' share of a pass reads nothing per working order: it
  folds the book's fact into the row the pass already read, and only when
  the fact would change it (`StrategyModule::fold_book_fact`,
  `store::frame_changes`). The fold, the order lookups of the
  order-update path, the writes that settle an unconfirmed order and the
  strategy's audit events run on the blocking pool (PROD-REL-02). A fold
  and the fill it applies to the run hold `fold_gate` together, so fills
  reach the run in the order their folds committed; the follow-ups (a
  pending stop, a finished run) run after it is released.
- A latency bound bounds only what the code under test decides. A write's
  own commit at `synchronous=FULL` is an fsync, and on a CI runner's disk
  one took 2.2 s, so a test of how long a write waits for another
  writer's lock measures that wait (`db::sqlite::take_lock_wait`), not the
  whole statement.

### Data and migrations

- **serde_json refuses a lone surrogate escape** (`\ud83d`, half an emoji a
  browser cut in a label), which `JSON.stringify` writes and Python reads.
  A body from the page that may hold one is repaired before it is parsed
  (`trading::chart_sync::tree::repair_lone_surrogates`, to `\ufffd`), or one
  label refuses the whole request. serde_json also reads at most 127 levels
  of nesting and, without `float_roundtrip`, may store a float one unit in
  the last place off.
- Migration names are recorded in the `migrations` table. Branches built in
  parallel pick the same next number (074 happened twice). The later merge
  renumbers its migration and the doc comment in its `store.rs`. Never rename
  a migration that has shipped in a release.
- DuckDB 1.5.6 writes a log it cannot replay when a table holding a foreign
  key to a table with a `CURRENT_TIMESTAMP` default is dropped, so a crash
  then bricks Historify. Historify migrations therefore run with
  `checkpoint_threshold = '0b'` followed by `CHECKPOINT`, `close()`
  checkpoints, and opening moves an unreplayable log aside, keeps it and
  raises a health alert. Do not remove any of the three.
- Never hold a pooled SQLite connection across an `.await` on network I/O.
- A report that holds a pooled connection for its whole computation starves
  the pool when several run at once: four Latency refreshes took all four
  `logs.db` connections, and the traffic, error and order log writers
  waited behind them (and failed after the pool's 10 s wait). Concurrent
  identical reports share one computation (`services::report_flight`: the
  Traffic page's `ReportFlight`, and the Latency page's `KeyedFlight`, one
  computation per latency group).
- Durability is chosen per store in `db::sqlite::Durability`:
  `openalgo.db`, which holds the order and obligation journal, runs at
  `synchronous=FULL`; `logs.db` and `sandbox.db` at `NORMAL`. The web runs
  everything at `NORMAL`; the difference is deliberate (ARCH-02). A new store
  picks its level there.
- The symbol master is replaced in stages (`db::sqlite::master_swap`,
  DB-01): `symtoken_next` filled in short transactions with a pause after
  each, one transaction that renames both tables and writes the owner, then
  the old table dropped. In one transaction a 200,000-row download held
  `openalgo.db`'s write lock for about 2.5 s on an M1, and every order
  journal write waited. Pooled connections retry a busy database every
  millisecond (`db::sqlite::retry_busy`, 5 s in all): SQLite's own
  `busy_timeout` backs off to 100 ms and kept missing the pauses between
  the short transactions. `symtoken`'s index names alternate between two sets,
  so a migration that changes its indexes goes through
  `master_swap::create_indexes`; a view or trigger on `symtoken` would follow
  the rename to the dropped table, so add none.
- **SQLite keeps no queue of writers.** A waiting statement polls, and a
  thread that has just committed can begin its next write between two
  polls. On a Windows runner a write polled about 3,300 times over the whole
  5 s and failed "database is locked" (`concurrent_searches_lose_no_count`,
  eight threads writing in a loop). A checkout while a statement is waiting
  steps back 2 ms first (`db::sqlite::writer_turn`). The same build failed
  that test 2 times in 80 on one Windows runner and 112 in 160 on another,
  so judge a change to this by runs side by side, never against an older
  run.
- **Open a writing transaction IMMEDIATE** (`db::sqlite::write_transaction`,
  or `BEGIN IMMEDIATE`). A read transaction that upgrades to a write is not
  retried by the busy handler: a deferred transaction that reads first
  takes the write lock only at its first write, and SQLite refuses that
  upgrade with "database is locked" at once while another connection
  writes, so `retry_busy` never runs. A scalping stop saved beside ordinary
  order traffic was refused that way (found by `tests/it/perf`).
  `db::sqlite::transaction_guard` fails on a deferred transaction outside
  its allowlist of read-only ones, each with its reason.
- A fold that writes a position and its watermark (the strategy book)
  commits both, and the buffered row it drains, in one transaction; a process
  lock orders callers but does not survive a crash (DB-02).
- The app opens its data folder through `AppState::open_upgrading`
  (`db::upgrade`, REL-02): it refuses a folder `data-version.json` says a
  newer version wrote, backs up every store before an older folder is
  migrated, and puts the backup back when the open fails. A new store (a
  database or key file in the data folder) goes into `db::upgrade::STORES`
  in the same change, or it is neither backed up nor restored. Anything an
  upgrade changes outside the folder (the OS keychain) is not in the
  backup: change it only after the open has succeeded. Tests open
  `AppState::open` directly; only the app start takes the folder lock
  (`DataFolderLock`), so a second copy of the app never backs up, restores
  or migrates a folder the first has open.
- A data backup lives only for the start that made it (REL-02 security
  review, `docs/port/data-upgrades.md`): deleted once the upgraded open
  succeeds or after it was put back. A leftover a start could not delete
  goes with the next action that deletes something a copy would hold
  (`db::upgrade::purge_backups`: forgetting a broker, any broker sign-out,
  a password change, a fresh start, account reset); a new action of that kind
  calls it too. Never add a manual restore of an older backup or keep
  backups "just in case": an older copy brings back forgotten broker keys,
  a revoked session, an old API key or a leaked password. `restore` stays
  private to `open_data`. Backup files and folders are created owner-only
  (never widened then narrowed; Windows inherits the data folder's ACL),
  and nothing in `backups/` is followed through a link.
- Every strategy configuration write (edit, Live opt-in, webhook lock,
  token) advances `sm_strategy.revision` and checks the status it refuses
  on in its own UPDATE or `BEGIN IMMEDIATE` transaction
  (`strategy/store/management.rs`). A start's claim and an edit compare
  against the revision they validated (SM-01, SM-02); a new configuration
  write must advance it too.
- A strategy read that fails is an error answer, never an empty list or
  "not found" (SM-04). The web's store turns it into an empty success; the
  desktop's `/api/v1/strategy` runs, orders and events answer the web's
  500 "An unexpected error occurred" instead.
- The same holds on a page (PROD-PAR-01): a read that fails keeps what the
  page last showed, marked with when it was read, and a list never read
  says it is not known; neither is shown as empty. The Health page once
  read its unconfirmed orders as `[]` on any failure, so a held order
  vanished after one failed refresh. Each of its reads is applied as soon
  as it settles, with its own time, and fails after a timeout
  (`components/desktop/health/useHealthReads.ts`): not all or nothing,
  and never held back by the slowest read or a stalled server.
- An OpenScript run trades the inputs its start read (PROD-TR-06, as the
  web's `start` hands them to the run): its page is served the snapshot
  kept on the run (`RunEntry::inputs`), never a later read of the saved
  settings, which answered a failure as `{}` and so ran the script's
  default quantity and risk. The page loads nothing from an answer that
  carries no inputs, and ends the run saying so. Saved parameters that
  cannot be read or are not ones a run may carry refuse the start (409,
  `Deployment::inputs_unusable`); they were read as `{}`, which ran the
  defaults too.
- A strategy order is Live or Sandbox by the run that placed it
  (`strategy/store/by_mode.rs`, SM-03, SM-05). A book of one mode is
  attributed only to that mode's orders, and the Detail page lists the
  other mode's residuals apart; a run whose mode the page does not know is
  unknown, never Sandbox; lifetime realized comes per mode from the server
  (`realized_by_mode` on the strategy). The web matches owners of every mode
  by contract and sums the at most 100 runs it loaded. `/api/v1/strategy/orders`
  keeps the web's order dict, without `mode`.

### Sandbox deviations from the web

The sandbox mirrors the web's engine; these deliberate differences fix
defects the web shares. Keep them when carrying web sandbox changes over,
and add each new one here.

- **A close counts as closed only once it fills** (SB-05). A MARKET close
  rests when there is no usable price. Close-all and the auto square-off
  report it as waiting for a price (same response keys as the web), and
  asking again, or the one-minute backup sweep, returns that close rather
  than placing a second exit (the sweep no longer cancels its own resting
  close). The web counted the placed order as closed and placed another
  each time.
- **Margin is checked again when an order fills** (SB-05). An exit placed
  against a position blocks nothing. If the position was closed or reduced
  by the time the exit fills, the fill opens or extends a position, and the
  margin that position needs is blocked then; when the account cannot carry
  it, the order is rejected with the insufficient-funds reason. The same
  check covers a modify that grew an order. The web opened such a position
  with zero margin.
- **Feed freshness is per symbol** (SB-01). The engine records the last
  usable tick of each watched symbol, only after the watched and
  positive-price checks, and its polling fallback quotes just the symbols
  that are stale (plus resting orders on symbols not yet watched). A
  watched symbol that stays stale is subscribed again with a backoff
  doubling to 5 minutes, which also retries a subscription that failed or
  that the full queue of feed calls turned away (`services::sandbox_feed`
  holds at most 1024 subscribes while the broker does not answer, besides
  the web's per-symbol cancelling; the web's queue has no overall bound). The
  web keeps one global timestamp, so any tick (a chart's, a watchlist's)
  kept a stalled symbol from ever being polled.
- **An old price is not filled at** (SB-06). Ticks and quotes carry the
  time this process received them, and a fill or GTT trigger waits when the
  price is older than `stale_quote_after` (30 s). The guarantee is receipt
  time only: broker quote timestamps are not part of the quote contract and
  are not relied on. The web has no receipt time.
- **Crypto margin and trade value include the contract value** (SB-03).
  Margin is `notional / leverage` with `notional = |qty| x price x
  contract value` (`funds::notional`), the multiplier P&L already used, so
  10 BTCUSD.P contracts (0.001 BTC each) at 60,000 hold 60 at 10x, not
  60,000. The web multiplies P&L only. Capital stays in rupees and crypto
  prices in dollars, with no conversion; the user docs say so.
- **Crypto books get P&L snapshots every day.** The 23:59 snapshot and
  the catch-up backfill use the market calendar (no weekends, no holidays)
  for the Indian exchanges, but a book that held or traded CRYPTO on a day
  gets that day's snapshot, whatever the day (`squareoff::snapshot_day`).
  The web snapshots every day on an install set up for a crypto broker and
  follows the calendar otherwise; the desktop has no such switch and asks
  the book. CRYPTO has no square-off time, so no MIS sweep and no
  leftover-MIS settlement at the 03:00 boundary touches a crypto position.
- **A size is never truncated.** A fractional smart-order `position_size`
  or GTT quantity is refused wherever it cannot be carried exactly: in the
  sandbox, on every venue but CRYPTO, and for any GTT
  (`order_service::smart`, `gtt_service`, `schemas::coerce_smart_order`).
  Only a live CRYPTO smart order carries a fraction, decided and sent in
  exact decimals. The web truncates (`int(position_size)`,
  `int(quantity)`), so a target of 0.5 closed the position and a 0.5 GTT
  became one for 0 with nothing blocked. Nor is a size clamped: a GTT
  quantity above a 32-bit integer is refused on every exchange, CRYPTO
  included, from `/api/v1` and from the GTT page's modify alike
  (`gtt_service::gtt_quantity`, PROD-TR-05).
- **An expiring index contract stops at 15:30 whatever the master or the
  calendar can tell** (openalgo#2727, `sandbox::expiry`). Expiry-day
  settlement on NFO and BFO ends with the contract's own session
  (`services::contract_session`). A contract the master does not hold is
  judged by the underlying its canonical symbol names, and a market
  calendar that cannot be read stands in the default hours
  (`market_calendar_service::sandbox_session_window`). The web gives the
  first the exchange's close (15:45) and reads the second as a shut
  exchange, so the contract settles the next day.

### Symbol master and the option tools

- **The master's `name` column is not an identity.** Brokers fill it
  differently: Fyers stores the contract description (`NIFTY 13 Oct 26
  25000 CE`), Upstox a company name (`VEDANTA LIMITED`), Shoonya and Zebu
  BFO the leading letters (`SENSEX` for SENSEX50, `M` for M&M). Comparing
  it with an underlying left the Option Chain without expiries on Fyers
  (October 2026). Expiry, chain, futures and calendar lookups key on
  `brokers::common::underlying` (`row_underlying`, `is_derivative_of`,
  `contract_kind`): the underlying read from the canonical symbol, else the
  `name` the symbol starts with (AliceBlue futures carry no `DDMMMYY`).
  `name` is for display and text search only. The web compares `name`
  (`database/symbol.py`, `blueprints/scalping.py`,
  `services/arbitrage_service.py`) and needs the same fix: a recorded
  deviation.
- **A live dropdown lists live contracts only.** `/search/api/expiries`,
  typed or not, drops expired and unreadable dates at the venue's cut-off,
  a stock contract on NFO or BFO at the 15:45 close it trades to
  (`options_service::listed_live`); the web keeps expired dates on the
  typed path and its pages then select a dead expiry. A tool that needs
  expired contracts asks for them deliberately, never through this lookup.
  With no master loaded it answers `master_ready: false`, and the tool
  pages show every outcome with Retry (`useExpiryLookup`).
- **Never slice an expiry before checking it.** A multibyte `expiry_date`
  split a character in `&expiry[..2]` and panicked the request. Read it
  through `options_service::Expiry::parse` or `parse_compact_expiry`, at
  every API, page and MCP boundary, before any master or broker lookup.
- **A tool page applies only the answer for what it shows now.** Loads take
  a token from `useRequestGeneration` (or the page's request id) that is
  invalidated as soon as the underlying changes, not when the next load
  starts, and a load waits until `expiriesFor` says the selected expiry
  belongs to the selected underlying. The web pages accepted whichever
  answer landed last.
- **A cached market field belongs to the session that sent it.**
  `MarketDataManager` merges a tick only into fields from the same
  WebSocket epoch; a reconnect, a new authentication or REST polling starts
  the symbol afresh, so an old depth never comes back stamped as current.
  "Streaming" means prices arrived recently, not that symbols were asked
  for.
- **A chain tool says what its numbers assume.** Gamma Density reports
  `atm_iv_source` (`atm`, `median`, or `assumed` for the 15% default),
  `estimated_iv_legs` and `pricing_reference`, and the page says when the
  IV is assumed; GEX, IV Smile, OI Tracker and Max Pain state their model,
  price reference and strike window (`ToolModelNote`). Straddle days to
  expiry count to the contract's cut-off its Greeks use
  (`options_service::contract_cutoff`); the web counts 12:30 for currency
  and 15:30 for the rest (openalgo#2792). The Greeks API, the chain and the chain
  tools price to the web's cut-off (`options_service::expiry_cutoff`: MCX
  and NCO at the calendar's session close, CRYPTO 17:30, XAUT 21:30), with
  no time floor, and answer settled Greeks from it to the session close
  (openalgo#2766). Test the arithmetic against values worked by hand,
  never against the kernel under test.

### Feed parity with the web

The rules the 1.0.7 parity work settled (in detail in
`docs/port/market-data-frames.md`; each corpus case declares its own
differences with their reasons):

- **Authority:** golden fixtures, then the web docs, then the adapter code.
  The docs win over an adapter that sends 0 or null for something the
  broker did not send: the field is left out, and no key is ever null.
- **Never copy a web defect** (a wrong number or unit, lost or stale data,
  a starved client): keep the right behaviour and declare it as a
  web-defect deviation with its reason. A type-only difference (1000.0 vs
  1000) is not a defect: follow the web, per packet if the web does.
- **A web alias follows its adapter** (unit, type, text form); the docs
  keys `ltt` and `timestamp` are always epoch ms.
- **Book levels are what the broker sent**: never pad, never drop a zero
  slot the broker sends; a Depth holder gets only books at its own depth.
- **A packet without a trade price** publishes no LTP or Quote frame; its
  book reaches Depth holders only.
- **Market-state values overlay** in the snapshot and go only on an
  explicit clear; per-packet values (exchange time) never carry over. A
  reconnect starts the merge afresh.
- **On a partial-update feed an omitted field is unchanged, not unknown**
  (the Noren four, Firstock, AliceBlue: their `tf` packets carry only what
  changed). `ft`, `ltt` and `pc` overlay within a connection as on the web;
  dropping them made `ltt` come and go on same-second ticks where every web
  client sees it. Where no value is known yet, the key is left out; a change
  is never worked out from the close when the broker's feed forwards its own.
- **A broker message is one packet.** Its Tick and Depth reach the bridge
  together, tagged with the connection session that sent them
  (`websocket/manager/packet.rs`): pair only inside a packet, never by
  peeking at a channel, and forget only what a replaced session said, so a
  pooled connection opening or a deep socket reconnecting leaves the others'
  quotes alone.
- **Acknowledgements tell the truth**: a subscribe is answered from the
  broker side, per item, before any of its data; an unsubscribe the broker
  refused keeps the owner. The web's refusal words are matched per broker
  (`feed::refusals`).
- **What the desktop sends the broker is part of parity**: match it unless
  it provably has no effect at the broker (logout frames included,
  `BrokerFeed::farewell_frames`).
- **One slow broker answer holds nothing else up.** A reconcile pass in the
  bridge only plans; admissions and releases run in tasks the bridge owns,
  and a tick loop never awaits a subscribe. A waited subscribe once held
  every other client's subscribe and the sandbox's prices.
- **A waited answer follows every path to the broker.** XTS refuses on the
  HTTP call, so first subscribes, cold-start replays, upgrades and
  downgrades all go through `BrokerFeed::admission_frames`,
  `mode_upgrade_frames` or `mode_downgrade_frames`. An upgrade or downgrade
  asks for the new mode first and lets the old one go only once the new one
  was taken (`Command::then_release`).
- **A retry joins the release already in flight** and answers with its
  outcome: asking again while the broker has not answered never reports
  success.
- **A reference to the market-data manager belongs to the broker session
  that took it.** `WebSocketManager::end_session` forgets every reference
  when a session ends, a new sign-in for the same broker included. A
  consumer that keeps its own record of what it holds ties each entry to
  the bus's session generation, never gives back one from an ended
  session (it would take another holder's: the strategies', scalping
  stops' and sandbox's did), and takes it again in the new session, as the
  web's internal client does once it has authenticated again (9512aa5fe):
  the 8765 clients through `bridge.resync`, Flow at its next read
  (`flow::triggers::feed`), strategies every 2 s
  (`tick_feed::FeedPrices::renew`), scalping stops every 2 s too
  (`scalping/monitor/watch.rs`), and the sandbox's feed worker, which
  follows analyzer mode and so outlives sign-ins, every 2 s too
  (`services::sandbox_feed`, `held.rs`). Such a consumer names its session
  with each take and release (`admit_in`, `subscribe_in`,
  `unsubscribe_in`; the bridge `admit_for` and `release_for`), and the
  manager counts nothing for a session the runtime has ended:
  `end_session` ends the teardown's generation and every earlier one in
  the same registry step as the forget (`websocket/manager/broker_session.rs`),
  so no take lands between the two. A renewal between that generation and
  the new session's took a reference nobody held, and so did an 8765
  client's take whose broker step spanned the sign-in; the broker streamed
  each until the next session change. A take answered for an ended
  session is not recorded, and is taken again once a new session begins.
- Adding or changing a broker's feed means corpus cases for every mode it
  offers, its order stream, a reconnect and a book clear, with `web.json`
  computed by its glue, before the change is done.

### Broker request limits

- **A broker's quota is per category and per window.** Fyers counts market
  data, orders and account calls separately, each per second, per minute
  and per day, by plan (`brokers::fyers::ratelimit`; Standard until the
  trader picks Prime on Broker Configuration, saved in
  `broker_rate_plans`). Every Fyers send claims its category's
  `common::ratelimit::Budget` at the moment it goes, so a caller that waits
  and gives up books nothing, and waits at most until its request's
  deadline. A throttle answer (HTTP 429, or code 429 in the body) pauses
  the whole category for the full Retry-After; a pause that outlasts the
  deadline is refused unretried, never shortened and sent early. Only a
  throttle answer is repeated, also for an order (it was not taken); a
  timeout or a dropped send never is. One request (a history in chunks)
  has one deadline and one retry budget, and a chunk that still fails
  fails the history instead of leaving a gap. Daily counts are saved per
  broker, category and IST day (`broker_daily_requests`, one row per
  broker and category; `services::request_budget_service`, at most 15 s
  apart and at quit), so a restart in the middle of the day keeps the
  day's count. The web paces one 8-a-second lane and counts no day: a
  recorded deviation.
- **A broker request waits at most ten seconds for its turn.**
  `common::ratelimit::Pacer::acquire` (and the Upstox, AliceBlue and
  Noren window limiters, on `common::ratelimit::Budget`) refuse a request
  whose turn is further away, before sending (`outcome::refusal`: never an
  uncertain order), and book a slot only when its caller's wait is over,
  so a caller dropped while it waits delays nobody. Turns on a `Pacer` go
  in arrival order. Background work that may wait (Historify) asks with
  `acquire_unbounded`; a new call site decides which it is.
  The web bounds the wait only under its gthread worker: a recorded
  deviation.
- **Orders take their own lane.** A broker that publishes no order rate
  paces places, modifies and cancels at `ratelimit::ORDERS_PER_SECOND`
  (10 a second, the exchanges' threshold above which a retail API
  client's algorithm must be registered) on a pacer apart from its data
  calls, so a queue of quotes or history never holds an exit back
  (RATE-02, RATE-03). The web paces none of these brokers' orders: a
  recorded deviation (maintainer decision 2026-10-16).
- **A missing open interest is not a zero.** Chains are quoted through
  `Broker::get_chain_quotes`, which says which legs came back without OI
  (`ChainQuotes::oi_missing`). Fyers answers from its native
  `/data/options-chain-v3` with the requested expiry's timestamp, and a
  returned contract is used only when the master puts it in that expiry
  (the web's fast path maps the nearest expiry onto any expiry by strike).
  The OI tools (`chain_tools_service::require_oi`) refuse a figure over a
  leg without OI, Max Pain refuses all-zero OI, and an OI change whose
  previous day could not be read is null, never the whole OI. The
  `/api/v1/optionchain` body keeps the web's zeros.

### Time, sleep and quitting

- **The monotonic clock stops while the computer sleeps; the wall clock
  does not.** A scheduler acts on every slot since its last look
  (`clock::ist_slots_between`), never on a window around now, or a laptop
  that slept across 15:15 wakes past its square-off (ARCH-03). A square-off
  passed over runs late in its own session; a start that late, or a
  square-off from an earlier session, is reported, not run.
  `services::lifecycle::wake` notices a wake from the gap between the two
  clocks and reconnects the feeds, asks the order reconciler for a pass and
  catches the sandbox up; something new that a sleep leaves stale is redone
  there too.
- **Quitting asks first while work runs or waits** (maintainer decision
  2026-10-16; `services::lifecycle::quit`, `commands::quit`), reading the
  update's inventory (`services::update::activity`) plus what waits for
  alerts or schedules, and saying that the keys lock at quit (KEY-01): a
  new kind of Live obligation goes into `Activity`, so the update and the
  quit warnings both name it. Quit from the Dock, an OS shutdown and a
  forced quit cannot be asked about (`docs/user/troubleshooting.md`).

### Security work

- **Broker sessions change under one lock.** Completing a sign-in, resuming
  one, ending one and forgetting the logged-in broker hold
  `BrokerAuthService::session_lock`, so two sign-ins finishing together
  never leave two sessions (memory, stored rows and streaming disagreeing).
  `revoke` takes the lock; code already holding it calls `revoke_held`, or
  it waits on itself forever.
- **Findings from a background security review are fixed before merge**, on
  the branch. MCP needed three rounds: unbounded fan-out, then caps that
  concurrency could bypass, then overflowing arithmetic and a cap check that
  parsed input differently from the code doing the work. The pattern that
  closed them: parse each input once into a typed value, check limits on that
  value with checked arithmetic, and reserve one shared budget before any
  work starts.
- **Count before allocating.** A size from a request bounds nothing until
  it is checked: a split counts its chunks with checked arithmetic and
  refuses more than 100 before building any (`batch_order_service::
  split_chunks`, PROD-TR-03: a schema-valid 2147483647 in chunks of 1 asked
  for 16 GiB first). The same holds for a size read from a broker: a
  scalping exit splits the position book's quantity through it and refuses
  more than 100 orders (`scalping::monitor::chunks`) rather than sending
  hundreds of orders from a wrong book. A test holds such a path to a cap
  on its largest allocation (`tests/it/alloc_support`), so a regression
  fails the test instead of swapping the machine.
- A route is public only if it is in the reviewed list in `server/tests.rs`,
  and a public route that changes state needs its own credential. A CSRF token
  is not one: `GET /auth/csrf-token` hands it to anyone.
- The session cookie is `SameSite=Lax`, so a cross-site link carries it on
  a GET. A GET with a side effect (the Definedge and Nubra login OTP texted
  as their page opens) runs only for a same-origin navigation
  (`middleware::same_origin_navigation`); otherwise the page offers the
  action as a CSRF-checked POST.
- Accept an advisory only when the vulnerable code provably never runs: an
  `ignore` in `.github/deny.toml` with the reason and a review date, the same
  IDs in `.trivyignore`, and the Dependabot alert dismissed as "not used" with
  the same reason.
- A CodeQL alert in an inline `#[cfg(test)]` module is fixed by moving the
  module to its own `tests.rs` (`foo.rs` declares `#[cfg(test)] mod tests;`,
  the body goes in `foo/tests.rs`), which `.github/codeql/codeql-config.yml`
  excludes by path; dismiss as "used in tests" only where it cannot move,
  after checking the line really sits in the test module. Test files named
  `foo_tests.rs` or `foo_tests/` are excluded too, and the code-health gate
  (`codeql_hidden`) fails CI if any glob in that config would leave out
  production code. A variable named `iv` trips the hard-coded-crypto rule,
  whether it means an interval or CPython's `float_pow` operand; rename it.
- Read a CodeQL taint alert's path (the SARIF's code flow, `gh api
  .../code-scanning/analyses/<id>` with `Accept: application/sarif+json`)
  before changing the sink. CodeQL resolves a call on `Box<dyn BrokerFeed>`
  to every implementation and taints every field read of a tainted value,
  so one feed holding a user id taints another feed's `self` (#226/#227:
  Angel's client code "reaching" the XTS subscription address). And
  `rust/cleartext-transmission` checks no scheme: an https-only type does not
  end it, since `Url::parse` carries the taint.
- Check a fix by disabling it locally and watching its test fail; never
  commit or push the disabled state, not even to a wip branch.
- Behind a tunnel or proxy on the same machine (ngrok, cloudflared) every
  caller is 127.0.0.1. Classify the caller once, in the outermost layer,
  with the one classifier (`server::source::classify`, stored as
  `Source`; the feed's handshake calls it too), and have every check read
  the stored value; a second parser of forwarding headers or `Host` is a
  way around the first. Loopback is local only without any forwarding header and with
  the app's own `Host`. No forwarding header is read as an address: tunnel
  callers are one identity, and bans and IP allowlists apply to network
  peers only.
- The built-in ngrok tunnel (`services::tunnel`) serves its connections in
  process with the app's router and marks each request
  (`source::ThroughBuiltInTunnel`), so it is a tunnel caller whatever its
  headers say. Only the paths in `server::tunnel::reach` are served through
  it (`/api/v1`, the two webhooks, `/mcp`; broker callbacks are sent on to
  `127.0.0.1`); the app and its sign-in stay local. A new public route is
  not reachable through it until it is added there, deliberately
  (`docs/security/known-residuals.md`).
- Refuse cross-site browser requests (`Sec-Fetch-Site`, a foreign `Origin`
  or `Referer`) before they reach any failure counter or rate limit: a web
  page can fire them blind and use up the trader's budget.
- Every check of an API key, token or webhook address counts a failure
  against the caller's budget (`middleware::failures_exhausted`,
  `count_failure`), however the credential arrives: body, URL, header or a
  WebSocket message. A key in a URL, the `/mcp` bearer token and the
  feed's `authenticate` were each left uncounted once. Check the
  credential first: a spent budget refuses only further invalid attempts,
  never a valid credential, so no stranger can lock one out. Exempt a
  request by refusing it before the check, never by skipping the count.
- Limits and bans keep five availability guarantees, held by one
  table-driven test across every surface
  (`availability_guarantees_hold_on_every_surface`): this computer (a
  loopback peer, never one granted by a list of interfaces) with a valid
  credential or session is never refused by a ban, budget, overflow or
  monitor rule, though it keeps its resource caps (the feed's 1 MiB
  message size and its per-connection message budget, which no other
  caller can spend); a valid credential from
  any source is never refused because of other callers (check it first);
  bans apply only to devices on the network, never to this computer, the
  tunnel identity or exactly the machine's own addresses, and are capped
  and expire; invalid traffic is
  always bounded (no path admits it unlimited when a table is full);
  password and code budgets stay per source. A new limit or ban is
  checked against all five and added to that test.
- Never charge valid traffic to a low limit strangers share. Tunnel
  callers are one identity, so behind a tunnel a valid credential gets its
  own window (`middleware::limiter_key`) and the shared limit is only a
  generous resource guard. A limiter that drops live entries when its
  table fills is a reset button (invented keys once flushed every
  lockout): evict only request windows, never a failure count inside its
  window; count a foreign IPv6 device by its /64 so rotating addresses
  takes one entry (devices in the machine's own prefix, which every home
  device shares, one by one plus an aggregate for the /64 that the limiter
  charges itself, so no surface can skip it); and once
  every entry is live, put new
  callers in one bounded overflow entry per limit, never evicted, that
  refuses only invalid credentials. None of this is for passwords or
  codes, which have per-source budgets only.
- A failure budget keyed by anything the attacker picks per attempt (a user
  name, a password, a code, a credential hash) or with an evict-oldest
  table can be spread or flushed. Key it by source and account, never evict
  one still counting, and count the attempt under the same lock that checks
  the wait, before verifying (`LoginBackoff::claim`), or parallel requests
  all pass the check.
- The account's remote sign-in budget (`ACCOUNT_FAILURES_PER_MINUTE` 20,
  `ACCOUNT_FAILURES_PER_HOUR` 100, every source but this computer
  together) is a throughput cap, never a lockout: a proven source (an
  address that signed in completely within 30 days, or a browser with the
  `openalgo_known` cookie of such a sign-in) is not held by it, only by its
  own budget, so strangers cannot keep the owner out. That budget is an
  entry of its own, never the overflow entry a full table puts new callers
  in; a request window it would share with strangers has one of its own
  beside it (`sign_in_guard::login_limited`); and a refused attempt is
  stored nowhere. (An exemption asked for after the overflow had replaced
  the caller's key exempted nobody: 2026-12-22 review, H1.) A proof is made
  only once a session was issued (`finish_sign_in`, under
  `issue_if_current`; `keep_browser` for the browser that changes the
  password) and belongs to its account generation (`SecurityManager::
  account_generation`, bumped by every change that replaces or deletes the
  login, never by a logout); a new way of replacing the login goes through
  one of those `SecurityManager` calls or bumps it. Bounded, and kept in
  `openalgo.db` as digests bound to the stored password hash, so a restart
  keeps the owner's way in and no proof of an older login ever counts
  (`server::sign_in_proofs::saved`, docs/security/known-residuals.md). A proof
  exempts only from the account's budget, never from the per-address
  request limits (`login_limited`) or the source's own budget, which bound
  what strangers sharing a proven address (NAT) get.
- A check of the password or code from a signed-in session (a password
  change, `/auth/2fa/configure`, a device approval's confirmation) is not
  held by the account's remote budget, which strangers can fill (2026-12-21
  audit, M5), so it spends the session's own budget instead
  (`server::session_checks`: 5 wrong answers an hour, whatever the
  address), and a session that spends it is signed out. A new check of
  that kind goes through `claim_signed_in` (or `session_checks::claim`),
  never through the account exemption alone: a stolen cookie replayed from
  many addresses must not get a guess per address.
- A pool strangers can enter before they authenticate makes place when it
  is full (the oldest entry of whoever holds the most leaves); it never
  refuses the next caller, or a few sockets held open keep every client out
  (the feed's `waiting` room, 2026-12-22 review, M1). nginx's own limits
  for a path stay above the app's (`server/nginx/openalgo-http.conf`): a
  webhook burst nginx refuses is lost orders (H3).
- An authenticated market data feed client (8765) is closed, with the
  web's `AUTHENTICATION_ERROR` frame and then 4401, whenever the API-key
  cache is cleared (`ApiKeyCache::clear`: a regenerated key, a password
  change, a broker session that ended or started), so a client keyed
  before a sign-out or key change cannot keep streaming. The web
  (openalgo#2277) closes only when the broker token changes (a sign-in
  with a new token, a logout, the session's end), with 1012 "Broker
  credentials changed" and no error frame, and keeps clients through a
  regenerated key or a password change. The wider close, its frame and
  4401 are a deliberate difference: the SDK and the /trading terminal
  (openalgo-charts' `OpenAlgoWsFeed`) reconnect after any close, and
  replay their subscriptions unaided only after a broker login or switch
  (a regenerated key, a sign-out or a broker logout refuses the
  reconnect's `authenticate`, after which the terminal stops retrying),
  and `MarketDataManager` and the WebSocket test pages, as the web's,
  reconnect after neither (a clean close). Anything new that changes what
  the key reaches clears that cache.
- A request without a signed-in session acts only on its own browser
  session. An anonymous `/auth/logout` once cleared every session, so
  anything that could reach the port, a tunnel included, kept the trader
  signed out.
- End a session in memory before writing that to the database
  (`BrokerAuthService::revoke`): a failed write must never leave a broker
  session that trades behind a "Logged out". A revoke is marked pending in
  memory and in a marker file in the data folder
  (`broker_auth_service::REVOKE_MARKER`) before memory is cleared, so
  neither a failed write nor a restart before the retry lets the session
  resume; the session poll, a resume or the next sign-in writes it. The
  marker records what is still to be revoked (`PendingRevoke`): every
  session after a logout or a switch, but after the daily boundary only
  what was authenticated before it and never a crypto session, so a retry
  never ends a session that should outlive it.
- A GET with a global effect (`/auth/logout` ending every session) runs
  only for a same-origin navigation: the Lax cookie rides on a link from
  another site in browsers without Fetch Metadata.
- Keys a password opened are trusted only once the password also matches
  the stored hash, read again under the lock a password change holds
  (`SecurityManager::open_for_sign_in`); a password that matches neither
  installs nothing.
- **A sign-in is an oracle unless every failure looks alike** (KEY-01
  review). An error raised after the password opened the vault (a failed
  write, keys that open none of the data) told a right password from a
  wrong one; an early return before Argon2 (a damaged vault, a keychain
  error, an unknown name costing one run where a known one cost two) told it
  by timing. The rules: read the install's key state before the name or the
  password (`key_state`), so a broken state answers the same whatever was
  typed; end every path with `hashing::pad_argon2_runs` (two runs, two per
  vault file); answer `Unreadable` and `FailedAfterProof` with "Invalid
  credentials" to anyone but the app window (`middleware::sign_in_from`). Loopback
  is not the app window: a browser tab and any local program are loopback
  too. What the keychain says (item names, paths, the system's text) goes to
  the process log at INFO only, never into a WARN or ERROR: those land in
  the error log the Diagnostics page serves over HTTP. Key material read
  from anywhere travels as `Secret`/`SecretBytes`, never as `String`.
- **The keys live in openalgo.db, locked with the password (KEY-01).** No
  code calls the OS keychain except the one-time move of an earlier build's
  keys at sign-in (`SecurityManager::open_for_sign_in`): only for a sign-in
  in the desktop window (whatever name is typed, so the prompt tells nothing
  about the name), only while no vault row exists, and the entries are
  deleted only after the copy is committed with `synchronous = FULL` and
  verified. A new install makes zero keychain calls (a test counts them).
  `KeyringStore` has no write code at all (`KeyStore::set` refuses), and
  only the test harness's `MemoryKeyStore` opens unlocked. Later, once the
  migration releases have shipped, the `keyring` crate and the Linux
  libsecret/dbus package dependencies go.
  Keys are installed only with the session a sign-in issues
  (`issue_if_current`); a sign-in waiting for its authenticator code keeps
  them in its pending browser session. The logout locks them together with
  every browser session (`SecurityManager::lock_with`), so no session
  issued just before it outlives its keys; the bots end as at an app exit
  and come back at the next sign-in. A new encrypted column is added to
  `key_vault::drop_encrypted_values`, `key_vault::witness` and the chart
  sync credential reader (`trading::chart_sync::credentials`, or named in
  its tests with why it is not searched) in the same change.
- **Every cache follows the web's rules** (`crate::cache::TtlCache`, the
  Rust `LockedTTLCache`): bounded, with a TTL; readers fill through the
  generation they read before their query; writers clear after their
  commit; logout, a password change or reset, a key rotation and a broker
  switch clear them. A new cache gets a race test and a row in the cache
  table of `docs/port/no-keychain.md`.
- **Browser storage is a plain file on disk** (the WebView profile, or the
  browser's for a dashboard opened in one). No secret goes into
  `localStorage`, `sessionStorage`, IndexedDB or a zustand `persist` store:
  1.0.0 kept the API key there, as the web does, beside a database in which
  every other secret is encrypted. The key now lives in memory only
  (`authStore` `partialize`) and AuthSync fetches it after each start. To
  drop a field from a persisted store, bump its `version` with a `migrate`:
  zustand rewrites storage on load only after a migration, so with
  `partialize` alone the old value stays on disk until the next change.
  Give it a `merge` that reads back only the persisted fields too: when the
  stored version matches, zustand's default merge copies every stored
  field into memory, a stray secret included (PROD-SEC-01).
- Fake tokens in fixtures must match the allowlist in `.github/gitleaks.toml`;
  prefer the `<APIKEY>`, `<USER_ID>`, `<EMAIL>` placeholders.
- **The daily secret scan reads every branch on GitHub, not only master.**
  `security.yml` runs `gitleaks git` over the full history of all refs with
  master's `.github/gitleaks.toml`, so a fake value pushed on any branch
  raises Code Scanning alerts against master until its allowlist entry is on
  master. In 1.0.4 the unmerged Agent branches raised 25 that way.
  - Prefer test values gitleaks does not match: the placeholders above, or a
    fake assembled at runtime (`["a1b2c3", "d4e5f6"].concat()`).
  - If an allowlist entry is unavoidable (vendored third-party test data, a
    value already in pushed history), land it on master in its own commit
    before pushing the branch that needs it, limited to the exact path and
    value pattern.
  - Before every push, run `gitleaks git --config .github/gitleaks.toml
    --redact .` in the worktree; it scans all local refs, as the daily scan
    does. A finding only in `refs/original` (left by a history rewrite) is
    local: delete that ref once the rewritten branch is pushed.

### Working with several agents

- Each agent works in its own worktree and pushes only after `cargo fmt
  --check`, `cargo clippy --all-targets --locked -- -D warnings`, the full
  `cargo test --locked`, `npx tsc -b`, vitest, `npm run doctor`, gitleaks
  and `python3 scripts/ci/code_health.py` pass on the tree being pushed. One
  unverified push once broke the build on master.
- Merge a feature branch through a temporary worktree on current master and
  rerun the full gates there; the registration files (`state.rs`, `lib.rs`,
  `routes/mod.rs`, `middleware.rs`, the public-route list in
  `server/tests.rs`, `migrations.rs`) conflict often, and both sides are
  almost always kept.
- When pausing, save unfinished work to a `wip/<topic>` branch, never to
  master.
- If GitHub rejects pushes with server errors, a merge through
  `gh api repos/<owner>/<repo>/merges` works; confirm the resulting tree SHA
  matches the tested one.
- Several agents each running `gh run watch` at its default 3-second interval
  put the account on GitHub's secondary rate limit (2026-11-08): every
  `gh run view` and job-log call answered 403 for a while. Poll with
  `--interval 120` (or `gh run view --json status` and a 120 s sleep), one
  poller per run, fetch a job's log once after the run completes, and wait
  5 minutes after a 403.
