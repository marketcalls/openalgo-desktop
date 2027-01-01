---
name: broker-integration
description: Add a broker to OpenAlgo Desktop or change an existing Rust broker adapter under src-tauri/src/brokers/. Use when porting a broker from the web's broker/<name>/ Python, wiring its sign-in (OAuth redirect, direct login with TOTP, Noren or XTS family member, bespoke), master contract, books, quotes, depth, history, margin, GTT or streaming feeds, when a broker is missing from Select Broker or Broker Configuration, or when debugging broker symbol, exchange, status or order-field mapping, a forged-callback refusal, or a token that reaches a log.
---

# Broker integration (Rust)

The broker's only job is translation: the broker's shapes in, OpenAlgo's
common symbol, order, book and streaming formats out. Business logic lives in
`src-tauri/src/services/`, never in an adapter. Analyzer mode short-circuits
to the sandbox engine before any broker call, so "it works in analyzer mode"
proves nothing about an adapter.

The web's skill is the companion for broker *behaviour* (rate limits, history
windows, order-type emulation, quirks per broker). Its references are in the
read-only web checkout at `openalgo/.claude/skills/broker-integration/references/`
(`cross-broker-reference.md`, `auth-and-login.md`, `data-and-account.md`,
`master-contract.md`, `streaming.md`, `order-updates.md`, `history-data.md`,
`rate-limiting.md`, `order-type-emulation.md`,
`hardening-and-verification.md`). This skill is the desktop's *mechanics*:
where each piece goes in Rust and how it is tested. Section 11 carries the
defect classes the web's broker fixes found, written for the Rust code.

## 1. Pick the family first

| Family | Shape in this repo | Members | Copy |
| --- | --- | --- | --- |
| Noren / Finvasia | `families::noren::NorenBroker` holding a `&'static NorenConfig` (hosts, `Dialect`, `Login`, master files, `TickRule`, `IndexNaming`, `MppScope`, `FundsM2m`, ...) plus `NorenHooks` fn pointers. A member dir is one `mod.rs` with `pub static CONFIG`, `pub static HOOKS` and `pub fn broker(symbols) -> NorenBroker`. | shoonya, flattrade, tradesmart, zebu | `brokers/shoonya/mod.rs` |
| Symphony XTS | `families::xts::XtsBroker` holding a `&'static XtsConfig` (`XtsLogin`, paths, `master_segments`, `stream_mode_codes`, `binary_decoder`, `XtsHooks`). Member dir is one `mod.rs` with `CONFIG` and `pub fn broker`. | fivepaisaxts, jainamxts, compositedge, rmoney, ibulls, wisdom, iifl | `brokers/fivepaisaxts/mod.rs` |
| OAuth redirect | Own module | zerodha, upstox, fyers, dhan, groww, arrow, paytm, aliceblue, definedge, pocketful, hdfcsky, hdfcsecurities, rupeezy, nuvama (its feed is plain TCP, through a loopback line relay) | `brokers/zerodha/` |
| Direct login + TOTP | Own module | angel, kotak, mstock, motilal, samco, sahi, tradejini, fivepaisa, nubra, indmoney, firstock | `brokers/angel/` |
| Bespoke | Own module | iiflcapital (REST + MQTT via the relay), deltaexchange (HMAC, `CRYPTO`, leverage) | as named |

The family is the code shape. How the trader actually signs in is decided per
broker by `catalog::auth_type` and `login_kind`, and does not follow the
table: Groww (TOTP or a pasted access token) and Definedge (OTP) sign in through the
in-app form, while the Noren members, compositedge, rmoney and iiflcapital
redirect. Check the catalogue, not the family, before wiring the login.

A white-label of Noren or XTS is a new `CONFIG` constant, not new code. Look
for `/NorenWClientTP/` or `/interactive/user/session` in its API docs before
deciding it is bespoke. If a config field cannot express a difference, add a
hook to `NorenHooks` / `XtsHooks` rather than forking the family.

A standalone module follows the existing layout (see `brokers/angel/` or
`brokers/kotak/`): `mod.rs` (the adapter struct and `impl Broker`), `auth.rs`,
`orders.rs`, `data.rs`, `funds.rs`, `mapping.rs`, `master_contract.rs`,
`streaming.rs`, optional `gtt.rs`, and `tests.rs` behind `#[cfg(test)]`. The
adapter takes a `SymbolResolver` in `new(symbols)` and keeps a clone of
`common::http::client()`; give it a `with_base_url(..)` (and
`with_feed_urls(..)` when it streams) constructor so tests can point it at a
local fake.

## 2. The `Broker` trait (`src-tauri/src/brokers/mod.rs`)

Required: `id`, `name` (the display name the UI shows), `logo`, `login_kind`
(`types::LoginKind::{Redirect, DirectTotp, TwoStep, AccessToken,
ApiKeySecret}`), `supported_exchanges` (the web `plugin.json` list, a promise
you must test), `capabilities` (`types::Capabilities`: `history`,
`multiquotes_batch`, `margin`, `gtt`, `streaming`, `order_feed`,
`depth_levels`), `timeframe_map`, `authenticate`, `place_order`,
`modify_order`, `cancel_order`, `get_order_book`, `get_trade_book`,
`get_positions`, `get_holdings`, `get_funds`, `get_quote`,
`get_market_depth`, `get_history`, `download_master_contract`.

Defaults you override only when the broker differs:

| Method | Default | Override when |
| --- | --- | --- |
| `begin_login(&creds)` | `Ok(None)`: the catalogue's authorize URL applies | the authorize address needs a broker call first (Dhan's consent). Called by `BrokerAuthService::start_oauth`. |
| `restore_session(&creds)` | nothing | per-login state the stored token does not carry must be rebuilt on resume after a restart (Kotak's UCC). Never sets password, TOTP or codes. Called from `broker_auth_service.rs` resume. |
| `on_logout()` | nothing | the adapter runs anything itself (an order poller, cached session state). Called by `BrokerRuntime::teardown` on logout, at the 03:00 IST boundary and at shutdown. Must be idempotent. |
| `create_feed(&auth)` | `Unsupported("streaming")` | the broker has a market-data socket. Returns `Box<dyn BrokerFeed>`. |
| `create_order_feed(&auth)` | `Unsupported("order_feed")` | order updates come from a socket (`OrderFeed::Socket`) or a poller you own (`OrderFeed::Stream(mpsc::Receiver)`, see `common::order_poll`). Leave unsupported when the market feed already carries them (Kite). |
| `single_session_stream()` | `false` | the market feed is the session's only socket and carries its order updates (Flattrade: one PiConnect session per login): the runtime reads the order book once after each reconnect and publishes what the gap missed, and the feed connects no more after the daily boundary (`broker_runtime::catch_up`, web #2507). |
| `create_depth_feed(&auth, levels)` | `Unsupported("depth_feed")` | a separate socket serves books deeper than 5 (Fyers 50, Dhan 20). `BrokerRuntime` asks for each `depth_levels` entry above 5. |
| `feed_depth_levels(exchange)` | `capabilities().depth_levels` | depth differs by exchange. The feed bridge uses it to answer 8765 subscribers. |
| `get_holdings_with_totals(&auth)` | holdings, `totals: None` (the service computes them) | the broker reports its own portfolio totals (Angel's `totalholding`). Used by `account_service`. |
| `get_multiquotes` | one `get_quote` per key | the broker has a batch endpoint; also set `multiquotes_batch`. Options tools ask for 180+ symbols. |
| `cancel_all_orders`, `close_all_positions`, `get_open_position` | built from the books | the broker has a native call. `close_all_positions` needs `symbols()` to return your resolver. |
| `calculate_margin`, GTT methods | `Unsupported` | the broker supports them; set the capability. Basket margin: never sum legs when a basket endpoint exists. |
| `place_order_exact`, `leverage_config`, `broker_type`, `set_leverage` | whole units, `IN_stock` | crypto only (deltaexchange). |
| `as_any` | `None` | a sign-in helper needs the concrete type (Definedge OTP, Samco IP check). |

`BrokerCredentials` and `AuthResponse` have redacted `Debug`. `AuthToken`
holds a `Secret`; read it with `expose()` only where the request is built.

## 3. Registration and the catalogue

1. `brokers/mod.rs`: `pub mod <name>;` and one line in `BrokerRegistry::new()`
   (`Arc::new(<name>::XBroker::new(symbols.clone()))` or
   `Arc::new(<name>::broker(symbols.clone()))` for a family member). Update
   the sorted id list in the `registry_shares_one_symbol_master` test.
2. `brokers/catalog.rs`:
   - `ALL_BROKERS` (web directory order) feeds `valid_brokers` in
     `GET /api/broker/credentials`.
   - `auth_type`: `OAuth` (browser redirect to `/<broker>/callback`) or
     `Form` (in-app form posted to `/<broker>/callback`).
   - `authorize_url_string`: the authorize URL with the server-generated
     `state`. Return `None` when `begin_login` builds it.
   - `extract_code`: which callback parameter carries the code. Spell it
     exactly (Zerodha `request_token`, Fyers `auth_code` and never `code`).
   - `callback_carries_state`: `false` only when the broker's redirect drops
     `state`. Such a callback is matched to the newest pending sign-in of that
     broker from the same browser session (single use, 3 minutes) and must be
     bound to an account.
   - `configured_account` and `CLIENT_ID_BROKERS`: the account a sign-in
     must come back for. Dhan and the Noren family take `client_id:::key` or
     a client id; Arrow, HDFC Sky, HDFC Securities, AliceBlue and Rupeezy take
     the Client ID entered on Broker Configuration. A state-less broker with no known
     account is refused, so a state-less broker must name its account here.
   - `login_binding` / `callback_binding` (Dhan's `consentAppId`),
     `posts_callback` (XTS `session=` form POST: compositedge, rmoney),
     `pasted_token` (tradesmart), `login_fields` and `credential_slot` (the
     in-app form fields and which `BrokerCredentials` slot each fills).
3. The redirect URL stays byte-identical to the web:
   `http://127.0.0.1:5000/<broker>/callback` (`ServerConfig::redirect_url_for`).
4. A new catalogue id changes the broker count, which three tests pin: the
   `ALL_BROKERS.len()` checks in `catalog.rs` and `setup_guide.rs`, and the
   `supported_brokers` answer recorded in
   `tests/fixtures/web/websocket/01_connect_auth_subscribe_flow.jsonl`
   (the feed server answers with `ALL_BROKERS`): add the id there by hand
   in the web's `VALID_BROKERS` order and note it in
   `tests/fixtures/web/INDEX.md`. The README, the guides and `CLAUDE.md`
   give the count too (`src/lib/brokerCatalog.test.ts` checks them), and
   the README and the user guide list every broker by name. Sahi's PR
   missed the three tests.

## 4. Symbols: every book returns OpenAlgo symbols

Orders, trades, positions and holdings must carry OpenAlgo `symbol` and
`exchange`, never the broker's trading symbol, or smart orders and
close-position silently mismatch. Resolve through `SymbolResolver`
(`common/symbols.rs`): `oa_symbol(brsymbol, exchange)`,
`oa_symbol_or_raw(..)`, `br_symbol(symbol, exchange)`, `token(..)`,
`brexchange(..)`, `by_token(exchange, token)`, `by_brsymbol(..)`,
`by_symbol(..)`. Map statuses to the web's lowercase strings (`complete`,
`open`, `trigger pending`, `cancelled`, `rejected`; `brokers::lower_status`
for the rest) and constants through `common::mapping` (`Exchange`,
`Product`, `PriceType`, `Action`, `OrderStatus`, `Validity`). Requests reach
you as `ResolvedOrder` / `ResolvedModify`, already resolved against the
master. Map a book row with `oa_symbol_or_raw`, which keeps the broker's
own symbol for a row the master does not list: once `symbol` and
`brsymbol` differ (a series suffix, below), a book that copies the
tradingsymbol reports a symbol no order can use.

## 5. Master contract

`download_master_contract` returns `Vec<SymbolData>` (`SymbolData` is
`common::symbols::SymToken`). Fill every web `SymToken` column: `symbol`,
`brsymbol`, `name`, `exchange`, `brexchange`, `token`, `expiry` as `DD-MMM-YY`
uppercase (empty when it never expires), `strike`, `lot_size`
(`lotsize`), `instrument_type` (`instrumenttype`), `tick_size`. Dropping one
breaks expiry pickers and option chains. Helpers in
`common/master_contract.rs`: `format_expiry`, `parse_broker_expiry`,
`normalise_expiry`, `format_strike`, `future_symbol`, `option_symbol`,
`split_csv_line`, `CsvHeader` (read columns by header name, not position).
Downloads use `http::DOWNLOAD_TIMEOUT`. Crypto per-row extras go through
`download_master` / `MasterContract`.

`services/master_contract_service.rs` decides when to download
(`should_download`, the broker's `cutoff`), stores rows in the `symtoken`
table (`db/sqlite/symbol.rs`), loads them into the shared resolver and emits
the web's Socket.IO events. Ground truth for symbol formats is the web's
`symtoken` for the same broker, or the web docs
`docs/prompt/symbol-format.md`.

### Series suffixes: the OpenAlgo symbol is NSE's Symbol, not the broker's

NSE lists a stock's base symbol and its series separately (Symbol `HFCL`,
Series `BE`). Brokers fold the series into the tradingsymbol for anything
outside EQ: Kite ships `HFCL-BE` and `EMBASSY-RR`. The OpenAlgo `symbol` is
the base symbol; `brsymbol` keeps the broker's tradingsymbol exactly,
because that is what `br_symbol()` sends on every order, quote and history
call (web openalgo#2463).

- **Which suffixes.** On NSE cash rows: `-BE`, `-BZ`, `-RR` (the REITs),
  `-IV` (the InvITs), `-SM` and `-ST`. Strip by the row's own series column
  when the broker has one; Kite has none, so Zerodha matches the suffix
  (`strip_nse_series_suffix` in `brokers/zerodha/master_contract.rs`).
- **Which not.** Debt and government securities (`-SG`, `-GS`, `-TB`,
  `-GB`, `-N0` to `-NX`) are not equity and keep their tradingsymbol. `-RL`
  rows have a bare twin (`HDFCSIINAV` and `HDFCSIINAV-RL` both exist).
- **Never create a duplicate.** `symtoken` has no unique key on
  `(symbol, exchange)` (migration 043) and `SymbolGeneration::build` keeps
  the first row of a duplicate pair, so two rows sharing a symbol store
  without an error and then send one stock's orders to the other. Keep the
  suffix wherever the bare name is already a symbol on that exchange, or
  two suffixed rows would claim it.
- **Map it back** in every book (section 4).
- **Changing it on a live broker is a breaking change.** A symbol saved as
  `HFCL-BE` names nothing after the next master contract download. Live
  books need nothing: they map the broker's `HFCL-BE` back to `HFCL`. What
  holds a quantity no running owner keeps in memory moves to the base
  symbol once the master is installed
  (`services/master_contract_service/renamed_symbols.rs`): the sandbox's
  orders, trades, positions, holdings and GTTs, and the strategy book's
  legs and order tags. A row stays when the base symbol already holds the
  same position (both names held); that is logged, not merged. Everything
  else stays under the old name and the trader redoes it under the base
  symbol. The CHANGELOG names each of these with what to do:
  - scalping stops and the scalping list: set the stop again;
  - Strategy module legs and runs, OpenScript deployments and their
    orders: edit the symbol, and close a position a run holds under the
    old name from the positions page;
  - Action Center queued orders: reject them and place them again;
  - Chartink symbol mappings: map the base symbol;
  - the `/trading` watchlists, chart alerts and Flow nodes: replace the
    symbol;
  - Historify: its watchlist rows fail every download until replaced, and
    the stored candles stay under `HFCL-BE`; add `HFCL` and download again.
- **A changed strike text is a rename too.** Angel's master wrote an
  option's strike with every ".0" removed until web openalgo#2515
  (EURUSD 1.05 as `EURUSD29DEC2615CE`); it carries the strike as written
  now (`format_strike`), and the same carry-over moves rows saved under
  the old text (`db::sqlite::symbol_renames::strike_text_renames`).
  AliceBlue's BSE names are the third case (#273): the day with its ordinal,
  and no year in the year of expiry, so one old name can fit contracts of two
  years. Such a rule also needs to know when the row was saved
  (`ordinal_date_renames`). Shoonya's and Zebu's cut BFO names are the
  fourth (web openalgo#3001): `SENSEX5028JAN2728400PE` was saved as
  `SENSEX28JAN2728400PE` (`cut_name_renames`). A cut name that is another
  contract's symbol (`SENSEX28JAN27FUT`) never moves, so the CHANGELOG tells
  the trader to close such a position before the update. Any
  master change that alters an existing instrument's OpenAlgo symbol needs
  such a rule, derived from the stored master alone.
- **A symbol search that finds HFCL proves nothing about its symbol.**
  Search matches substrings, so it shows HFCL-BE for "HFCL". Only an exact
  lookup of NSE's own list does: the Nifty 500 check.

### The Nifty 500 check (required for every broker)

Every broker must store all 500 Nifty 500 constituents on `NSE` under the
`Symbol` column of NSE's list, each exactly once.
`scripts/check_nifty500.py` (standard-library Python) prints
`NIFTY 500 COMPLETE` and exits 0, or names each constituent it could not
find with what the master holds instead. It downloads NSE's
`ind_nifty500list.csv` (or takes `--nifty-csv` for a saved copy) and skips
rows NSE marks as placeholders (ISIN beginning `DUM`, such as `DUMMYHEG`).
Zerodha failed it with 495 of 500 until HFCL-BE, STLTECH-BE, EMBASSY-RR,
BIRET-RR and BAGMANE-RR were given their base symbols. A missing
constituent is fixed in the master contract, never worked around in a
consumer.

The web's script reads the web's own `db/openalgo.db` by default. The
desktop's master lives in the trader's data folder, which no agent may open
(CLAUDE.md, the shared machine), so this port has no default source: it
takes one, and refuses a path inside the app's data folder
(`com.openalgo.desktop` under Application Support, `XDG_DATA_HOME` or
`%APPDATA%`) before opening anything, however the path is spelled: the
folder's identity decides, so another letter case, a link or macOS's
`/System/Volumes/Data` is refused too (`test_check_nifty500.py`, run in CI).

```bash
# The master as the app stores it: sign in to the broker in the dev_server
# example (temporary data folder; it holds 5500 and 8766, so check
# `lsof -nP -iTCP:5500 -sTCP:LISTEN` first), let the master download, then,
# while it still runs (its folder is deleted at exit):
python3 .claude/skills/broker-integration/scripts/check_nifty500.py --db <data folder it printed>/openalgo.db

# The adapter's parsed rows, before anything is written:
python3 .claude/skills/broker-integration/scripts/check_nifty500.py --rows-csv rows.csv
```

`rows.csv` needs `symbol`, `brsymbol` and `exchange` columns. Write it
from the adapter's own parser and a saved copy of the broker's instrument
file, in a scratch test you do not commit (the scratch path is yours):

```rust
#[test]
fn dump_rows_for_nifty500_check() {
    let raw = std::fs::read_to_string("<saved instruments file>").unwrap();
    let mut out = String::from("symbol,brsymbol,exchange\n");
    for r in parse_instruments(&raw).unwrap() {
        out.push_str(&format!("{},{},{}\n", r.symbol, r.brsymbol, r.exchange));
    }
    std::fs::write("<scratch>/rows.csv", out).unwrap();
}
```

## 6. Streaming

Implement `common::streaming::BrokerFeed`: `broker`, `prepare` (async work
before each connect: authorize call, socket token; `PrepareError::AuthFailed`
stops the manager), `ws_request`, `on_connected` / `on_authenticated` /
`awaits_auth_ack`, `subscribe_frames`, `unsubscribe_frames`,
`mode_change_frames`, `parse` (frame to `FeedEvent::{Tick, Depth,
OrderUpdate, AuthOk, AuthFailed, Heartbeat, Reply}`), `heartbeat`,
`supported_depth_levels`, `is_auth_failure`.

The feed is driven by `websocket::WebSocketManager`
(`src-tauri/src/websocket/manager.rs`): one owned supervisor task, connect
timeout, close-before-reconnect, capped exponential backoff with jitter, stall
timeout, re-subscribe on reconnect, reference-counted subscriptions, bounded
command channel and a bounded broadcast (`TICK_CHANNEL_CAP`) whose slow
receivers see `Lagged`. You write no reconnect loop. `services/broker_runtime.rs`
starts the market feed, the depth feed and the order feed on login and tears
all of them down (one `JoinSet`, three managers) on logout.

A transport that is not a broker WebSocket (IIFL Capital's MQTT) or an
upstream session that must be relayed (Nubra's order socket) goes through the
loopback relay, `common/relay.rs`: implement `Upstream::open` and `Session`,
start it with `RelayHandle::start` / `ensure_started`, and point
`ws_request` at `RelayHandle::url()` (`ws://127.0.0.1:<port>/<secret>`).
Readiness and refusals reach `parse` as control frames (`relay::control`).
The relay owns one listener and one session, aborted with the handle.
Nuvama's newline-delimited JSON over plain TCP has a line relay of its own
on the same control frames (`nuvama::tcp_relay`), which also batches the
whole-set subscribe requests Nuvama needs.

Send the keepalive the web sends to the same socket: `heartbeat()` with
its interval, and `heartbeat_reply_timeout()` when the web sets a
`ping_timeout` (websocket-client `run_forever(ping_interval=30,
ping_timeout=10)` is `WEB_PING_INTERVAL` / `WEB_PING_TIMEOUT` with
`streaming::ping()`; the web's order sockets default to
`WEB_ORDER_PING_INTERVAL`, 20 s). The manager's stall watchdog replaces a
socket that hears nothing for 90 s, so a feed without a heartbeat is
reconnected whenever its broker goes quiet (Kotak, Dhan, Samco and Kite
were, until 1.0.3). Behind a relay, the relay passes the broker's answers
to its keepalive on as pongs (`relay::down_or_alive`, the MQTT relay's
PINGRESP).

Ticks carry OpenAlgo symbols, epoch-millisecond timestamps, and
`NormalizedTick::derive_change` for change and percent. The 8765 contract
(modes 1/2/3, depth 5/20/30/50) is checked by `tests/it/feed_conformance.rs`.

## 7. Secrets and redaction

- One HTTP client: `common::http::client()` (timeouts built in). Never
  `reqwest::Client::new()` in an adapter.
- Every request, socket and transport error that may be logged or returned
  goes through `common::redact`: `http(e)` (a `reqwest` error without its
  URL), `ws(e)` / `ws_error_kind(&e)` (a socket error by kind only),
  `redact(AppError)`, and `url_safe_error(&e)` / `url_safe(text)` for log
  lines (keeps scheme, host, path; drops userinfo, query, fragment). Brokers
  that put a key or token on a URL (Kite's ticker, HDFC, mStock) leak through
  `reqwest`'s `Display` otherwise.
- `lib.rs::log_filter` pins `tungstenite` at info because it traces the
  handshake URL; do not lower it.
- Trader-facing messages come from `AppError::client_message`; the detail
  goes to the log once, at the boundary.

## 8. Tests to write (in the same commit)

Fixtures: `src-tauri/tests/fixtures/brokers/<broker>/` (recorded broker
payloads: `order_book.json`, `positions.json`, `holdings.json`,
`quote.json`, `master.json` or `instruments.csv`, `errors.json`, ...). Use
`<APIKEY>`, `<USER_ID>`, `<EMAIL>`; fake JWTs end in `.sig`, `.signature` or
`.c2ln` (the gitleaks allowlist in `.github/gitleaks.toml`). Never a real
account id or token.

1. **Mapping unit tests** in `src/brokers/<broker>/tests.rs`, loading
   fixtures with `include_str!(concat!("../../../tests/fixtures/brokers/<broker>/", $name))`
   (see `brokers/zerodha/tests.rs`): master rows by header name, every book
   to OpenAlgo symbols and statuses, order payloads equal to what the web
   sends, quotes and depth, history candles (epoch seconds, oldest first),
   funds, margin, error mapping to trader-facing text. Where the web
   recorded the same instrument, compare against `tests/fixtures/web/rest/`
   (`web_fixture` in the Zerodha tests).
2. **HTTP round trip** in `src-tauri/tests/it/` against a local axum fake on
   an ephemeral port (`with_base_url`): headers, request bodies and the mapped
   answers for auth, orders, books, funds, quotes, depth, history, margin,
   GTT. Model: `tests/it/broker_angel_http.rs`; batch modules in
   `tests/it/brokers_noren.rs`, `brokers_xts.rs`, `brokers_oauth_batch/`,
   `brokers_direct_batch_a/`, `brokers_direct_batch_b/`. A new file is a new
   `mod` line in `tests/it/main.rs`.
3. **Secrets never leak.** Model: `tests/it/brokers_direct_batch_b/secrets.rs`.
   Drive every auth, REST and socket error path with sentinel credentials
   (`const S: &str = "SENTINELq7Zx"`, a digit sentinel for TOTP/PIN), against
   a closed port (transport errors carry the URL) and a fake that refuses
   everything. Capture tracing at TRACE with a `fmt()` subscriber writing to
   a buffer (`tracing::subscriber::set_default`), assert the capture is not
   empty (else the check is vacuous) and that the sentinel appears nowhere:
   logs, `Display`, `Debug`, `client_message`. For a single error helper, the
   precondition pattern in `brokers/hdfcsky/tests.rs`
   (`transport_errors_lose_their_url_before_logging`): assert the raw error
   does carry the secret, then that the redacted one does not.
4. **Feed parsing** of recorded frames (`parse` to `FeedEvent`, binary
   offsets, subscribe frames), and for a feed with its own task a hygiene
   test like `tests/it/broker_groww_hygiene.rs` or
   `broker_upstox_feed_hygiene.rs` (tasks and descriptors back to baseline).
5. **Sign-in refuses forgeries.** When the broker's callback is state-less,
   uses a client id, posts its callback or takes a pasted token, add its
   cases to `server::tests::every_way_to_create_a_broker_session_refuses_a_forged_attempt`
   (`src-tauri/src/server/tests.rs`; the broker joins `family_harness`) and
   update the table in `docs/security/known-residuals.md`. Run:
   `cargo test --lib every_way_to_create_a_broker_session`.
6. `cargo test --lib catalog` for `extract_code` / `authorize_url` /
   `configured_account` cases.

Run (from `src-tauri/`, with the shared target dir):

```bash
export CARGO_TARGET_DIR=/Users/openalgo/openalgo-desktop/openalgo-desktop/src-tauri/target
cargo test --locked --lib brokers::<broker>
cargo test --locked --test it broker_<broker>      # or the batch module name
cargo clippy --all-targets --locked -- -D warnings
(cd .. && python3 scripts/ci/code_health.py)        # CLAUDE.md, Code health
```

A new broker is new code, so it meets the Code health limits in full: an
adapter over 1,000 lines splits into `auth.rs`, `orders.rs`, `streaming.rs`
and `mapping.rs` the way the existing brokers do, and a shared shape belongs
in its family's generic code, not in a copy.

## 9. Frontend touchpoints

- `src-tauri/src/brokers/setup_guide.rs`: the broker's entry on the Broker
  Configuration page (`src/pages/BrokerConfig.tsx`, served by
  `GET /api/broker/list`): the display name, the keys it needs labelled the
  way the broker names them (API key, secret, the client id for
  `catalog::CLIENT_ID_BROKERS`, the market-data pair for XTS), a hint per
  key, the sign-in banner and the redirect URL hint. A key the broker reads
  as values joined by `:::` (`client_id:::api_key`) lists them as the
  field's parts (`joined_key` with a `*_KEY_PARTS` table): the page asks for
  each in its own box and joins them, and `key_format_error` refuses a save
  missing one. Add the broker's docs.openalgo.in page to `DOCS_PAGES`. Its
  table test (`every_broker_has_help_consistent_with_its_sign_in`) checks
  the entry against the catalogue; a new broker needs an entry and nothing
  in TS.
- Select Broker (`src/pages/BrokerSelect.tsx`) starts each sign-in the way
  the server reports it: `sign_in` (`catalog::sign_in`) on
  `GET /api/broker/list`. `redirect` goes to `GET /<broker>/initiate-oauth`
  (the server builds the URL and records `state`; the page never sees the
  API key), `form` to `GET /<broker>/callback` (which opens the in-app login
  card, sending Definedge's and Nubra's OTP first), `saved_keys`
  (`catalog::SAVED_KEY_BROKERS`: the keys are all the adapter needs) signs in
  with one CSRF-checked `POST /<broker>/callback` and no fields; a `GET` of
  that callback signs in nothing. A failed redirect sign-in comes back to
  `/broker?error=..&broker=<id>` and shows on that card.
  `server::tests::sign_in` drives every catalogue broker this way.
- `src/pages/BrokerTOTP.tsx` carries the web's per-broker form copy for
  direct-login brokers; keep it close to the web's
  `frontend/src/pages/BrokerTOTP.tsx` and make its field names match
  `catalog::login_fields` / `credential_slot`.
- `Broker::logo` returns `/logos/<broker>.svg` by convention, but no logo
  files ship in `public/` today; do not add one without the others.

## 10. Porting from the web's `broker/<name>/`

| Web Python | Desktop Rust |
| --- | --- |
| `plugin.json` | `id`, `name`, `logo`, `supported_exchanges`, `broker_type`, `leverage_config` |
| `api/auth_api.py` `authenticate_broker` | `auth.rs`, `Broker::authenticate`; callback params in `catalog.rs` |
| `api/order_api.py` | `orders.rs`: place, modify, cancel, books, `cancel_all_orders`, `close_all_positions`, `get_open_position` |
| `mapping/transform_data.py` | request payload builders and enum maps in `mapping.rs` / `orders.rs` |
| `mapping/order_data.py` | book mappers in `mapping.rs` (OpenAlgo symbols, lowercase statuses) |
| `api/data.py` `BrokerData` | `data.rs`: quote, multiquotes, depth, history, `timeframe_map` |
| `api/funds.py` | `funds.rs` |
| `api/margin_api.py`, `api/gtt_api.py` | `calculate_margin`, GTT methods |
| `database/master_contract_db.py` | `master_contract.rs` |
| `streaming/*_adapter.py`, `*_websocket.py` | `streaming.rs` (`BrokerFeed`); no thread, no ZMQ, no reconnect loop |
| `utils.httpx_client`, `utils.logging` filter | `common::http::client()`, `common::redact` |
| `utils.mpp_slab` | `common::mpp` (`protected_price`, `round_to_tick`) |
| per-broker `test/test_<broker>_*.py` | Rust unit and `tests/it` cases with the same inputs and expectations |

Read the web code and its tests for behaviour, then reproduce shapes, not web
bugs (`tests/fixtures/web/INDEX.md` lists the observed defects). Never edit
the web checkout.

## 11. Defect classes from the web's broker fixes

The web reviewed its broker fixes of September to November 2026 (web
7b253a907, marketcalls/openalgo#2483) and wrote the lessons into its skill
and QA checklist. Many hold here by construction (the typed `PriceType`,
the three placement outcomes, `book_read`, the feed corpus) or are already
CLAUDE.md rules (feed parity, broker request limits). These are the ones a
Rust adapter can still get wrong, each with the code that holds it and the
check that proves it. The web's gthread section (pacers, executors and
imports under its worker classes) has no desktop counterpart:
`common::ratelimit::Pacer::acquire` already refuses a turn more than ten
seconds away.

**Orders**

- **A throttle text or code the broker does not document as a refusal
  before processing does not prove a write was not taken.** IIFL's
  fallback matched its generic EC003 error ("try after some time") as a
  throttle, so one order could go out four times; a timeout or a dropped
  connection proves nothing either. Such a write is sent once and answered
  as not confirmed (`AppError::uncertain`, as `iiflcapital/mod.rs` does).
  Check: a fake that answers the place that way sees exactly one request.
- **A documented throttle answer on a write is an open question**: an HTTP
  429, or Fyers' code 429 in the body. CLAUDE.md ("Broker request limits")
  reads both as decided before the order was taken, so Fyers repeats a
  place, modify or cancel after the wait for either
  (`fyers::FyersBroker::raw_in` with `is_throttle_body`; tests in
  `tests/it/broker_fyers_adapter.rs`), and Delta Exchange, Groww, Sahi,
  Nubra and Dhan's sandbox repeat an HTTP 429, as their web adapters do.
  The web's skill now says never to resend even that. Until the maintainer
  decides (raised in the 1.0.10 sync), keep those adapters as they are and
  do not report their repeat as a defect; give a new adapter whose broker
  does not document its throttle answer as a refusal before processing the
  IIFL treatment above.
- **A tag the broker treats as a client order id is unique per order.**
  Kotak refuses a reused `ig`, so a fixed tag placed only the first order
  of the day (#2178); `kotak::mapping::order_tag` adds a UUID. Check: two
  placements carry different tags.
- **Modify sends the trigger in the field the broker reads.** Angel reads
  `triggerprice`; sending only `stoploss` answered success and left the
  trigger unchanged (#2279; `angel::mapping` sends both). A success reply
  proves nothing: certification reads the broker's book.
- **An order id is text, percent-encoded in a URL path**
  (`urlencoding::encode`, as Zerodha, Dhan and Rupeezy do), or checked
  against the broker's id shape first (`iiflcapital::mapping::safe_order_id`,
  XTS digits only). The id in a cancel or modify is the API caller's text.
  Rupeezy's `OFPIM00001?:` cut the path and cancel answered "not found";
  XTS's 20-digit ids collapsed into one through a float (#2468).
- **A cancel-all or modify on an unreadable order book is an error, never
  "nothing to cancel"** (Rupeezy on the web). Cancel-all reads the book;
  a single cancel or modify reads it only where the broker's request needs
  the row's fields (Nuvama and Paytm: `nuvama::orders::find_order`,
  `paytm::orders::cancel_order`). A broker that cancels by id sends the
  cancel at once, as its web adapter does (`zerodha::orders::cancel_order`,
  `dhan::orders::cancel_order`), with no book read on the orders path.
  Where the row is read, its failures stay apart: an id the book does not
  list is `AppError::NotFound` (404) with nothing sent; where the adapter
  checks the row's state, as Paytm does, a row no longer working is
  refused naming its current status (`AppError::Validation`, 400, matched
  against the broker's whole status vocabulary, Paytm #2374); a read that
  fails stays that read's error. Check: one test for each failure the
  adapter has.

**Books**

- **An empty-book answer is an empty book, for every book, and logs
  nothing above debug.** The order reconciler reads the order book every
  5 s while an owner holds an open order, and `common::order_poll` polls
  every 5 s, so a warning per empty read floods the log and a refusal
  stops cancel-all and the Orders page. Map the broker's own answer inside
  its book read: a code (`nuvama::client::EMPTY_BOOK_CODES`: ETRD0007
  orders, ETRD0002 trades, ETRD0004 positions; ETRD0007 was missing until
  web #2479), or a short message through
  `common::position_read::says_no_positions` with the broker's fields
  (Samco, Kotak; Noren's `no data` through
  `families::noren::transport::is_no_data`). Everything else stays an error
  (`book_read`, BR-03), a server error carrying the code included. Check:
  one test per book with the broker's empty answer, and the same answer on
  a 5xx.
- **A trade is counted by its own fill.** Noren repeats the order's `qty`
  and running `avgprc` on every fill row; the fill is `flqty` at `flprc`
  (Flattrade #2480).
- **One status map per broker, shared by the book and the order stream,
  exact values first.** A substring rule reads "cancel pending" as
  cancelled (the web's Nuvama map); `nuvama::mapping::normalize_status`
  takes every `... pending` but a trigger as open, and `zerodha::mapping`
  lists Kite's transient states (VALIDATION PENDING, MODIFY PENDING,
  CANCEL PENDING, AMO REQ RECEIVED). Check: a row with a modify or cancel
  in flight reads `open` in the book and on the stream. The book presents
  a state differently from the stream only where the web adapter does:
  Kite's REST book shows `trigger pending` as `open` while its stream
  keeps `trigger pending` (`zerodha::mapping::book_status` over
  `map_status`, web #2185, pinned in `zerodha/tests.rs`). Do not merge the
  two.
- **Rows are matched on the id the master stores**: Kotak holdings by
  `exchangeIdentifier`, not `instrumentToken` (#2367); a position by its
  token, never the broker's display name (RMoney #2292). Read errors from
  the field the broker's docs name (Kotak's is `emsg`).
- **A carried position shows the traded average** (XTS
  `ActualBuyAveragePrice` over `BuyAveragePrice`, #2468; Kotak's carried
  CNC cost from holdings, `kotak::carry_cost`).
- **Every price of a book is scaled by the unit the broker documents for
  that field**, through one helper, never by a value threshold: Groww
  divided prices above 1,000, so Rs 1,001 read as 10.01 (#2173). A field
  whose unit is undocumented is left out.

**Margin**

- **Report the figure the basket endpoint means.** Flattrade's
  `marginusedtrade` is post-hedge but includes margin already in use, so
  `MarginApi::BasketLessInUse` subtracts `/Limits` `marginused` (#2156,
  #2436); Kotak reports `ordMrgn`, not `reqdMrgn` (`kotak::funds`). A leg
  that cannot be resolved fails the basket by name
  (`market_data_service::margin`). Check: the same figure on a flat
  account and on one with a working order.

**Master contract**

- **On the Indian exchanges `instrument_type` is `EQ`, `FUT`, `CE`, `PE`
  or empty.** Every non-derivative row on a cash exchange is `EQ`:
  indices, G-secs, ETFs, every series code. Trim the column; never store a
  series or a padded value (Fyers `GB`, 5paisa `BE`, TradeSmart's series
  column, Kotak `"  "`). `CRYPTO` follows the web's
  `docs/prompt/crypto-symbol-format.md` instead: `PERPFUT`, `SPOT` and the
  other Delta contract types (`deltaexchange::master_contract::instrument_type`).
  Still open, against the web checklist's `EQ` (MC-04): Shoonya, Zebu,
  Firstock, Motilal, IIFL Capital, mStock, Samco, Nubra and the XTS index
  lists type index rows `INDEX` here, and the XTS family keeps BSE's
  series codes, as their web adapters do. Until the maintainer decides
  (raised in the 1.0.10 sync), follow the web adapter, since
  `instrumenttype` reaches `/api/v1/search` and `/api/v1/instruments`.
  TradeSmart is not among them: web #2475 types its index rows `EQ`, and
  the 1.0.10 TradeSmart port follows it.
- **An expiry sentinel (0, -1, the epoch) is no expiry** and clears the
  type with it: Kotak stored `GOLD01JAN70` (#2114); `kotak::master_contract`
  gives a row that never expires neither.
- **`name` is never blank**: fall back to the trading symbol (Kite ships
  about 8,200 cash rows with none, #2123).
- **`lot_size` is units, per contract row**: MCX CRUDEOIL is 100, though
  Kite counts contracts (`zerodha::master_contract` converts). A lot
  revision applies to new expiries only, so one underlying can carry two.
- **Derivative symbols are built from the columns**, never copied from the
  broker's tradingsymbol (Groww ships `SENSEX26O2274900CE`, #2194). An
  underlying keeps its digits, `&` and `-` (360ONE, M&M, BAJAJ-AUTO; never
  SENSEX for SENSEX50): `common::underlying::extract_underlying`.
- **One contract listed twice keeps its newest listing**, the highest
  token (`fivepaisa::master_contract`). Rows OpenAlgo cannot place (no
  OpenAlgo exchange, no symbol) are dropped, or they collide with real
  ones.
- **A failed or empty known segment fails the download.**
  `download_master_contract` returns an error and the service keeps the
  stored master; a segment skipped quietly returns a partial list, and the
  swap installs it as complete. A segment the parser does not know may be
  skipped (Tradejini's undocumented groups, #2341). When an auxiliary list
  (an index endpoint) fails, carry the stored rows forward
  (`Broker::carries_stored`, as Firstock does), never drop them.

**History**

- **Windows and stamps are IST** (`chrono_tz::Asia::Kolkata`), never the
  host's zone: a daily candle at 18:30 the day before means a missing
  +5:30.
- **A chart refuses the whole series over one bad candle.** Repair through
  `common::history::repair_candles` (Noren, Kotak, Tradejini); drop bars
  after the close with `drop_bars_after_close` and the calendar (Dhan
  #2308), and any bar outside the requested window (5paisa). Know a
  pre-open bar by its shape (the day's first bar, flat, no volume, more
  bars after it, #2475) or by the session's open in the market calendar
  for that day, never by a fixed 09:15: on Muhurat 2026 (14:20) Noren's
  TPSeries sent 14:05 to 14:19 bars that a 09:15 check let through
  (Flattrade #2482). Never fabricate a candle.
- **Intraday bars are stamped at their open on the session grid** (09:15
  for NSE cash): `/trading` refuses a 45m or 2h series built from bars off
  it (Nuvama #2461, `nuvama::data::bar_open`).
- **Empty is not failed.** A window with no candles is an empty success,
  passed at once; a refusal (bad symbol, rejected token) is an error and is
  not retried; only a throttle or a dropped connection is retried, within
  one budget (`fyers::data`, BRL-04, #2438). A range beyond the broker's
  lookback returns what exists, not an error (Kotak #2094).
- **Intraday volume is per bar**, not the day's running total (Groww
  #2194), and a multi-day reply's last bar of each day equals the
  single-day reply's (Shoonya #2360).
- **Today's bar is patched by the OpenAlgo exchange**, not the broker code
  the request used (Flattrade sent `BSE` for SENSEX, #2196); a history
  endpoint may name indices its own way (TradeSmart, #2475).

**Streaming and the order stream** (beyond CLAUDE.md "Feed parity with the
web")

- **Data silence is judged on market data alone**, once data has flowed
  for a while, never on a frame count: a Noren session answered heartbeats
  with no ticks all day (Flattrade #2089). `BrokerFeed::data_stalled`
  carries it (Noren, XTS, Nuvama, Pocketful); the manager's 90 s stall
  catches total silence only.
- **A network outage is retried at the capped backoff for ever**; only an
  auth refusal ends the manager. A broker that refuses with something
  other than 401/403 (Tradejini's close 4001, #2477) is mapped to
  `FeedEvent::AuthFailed` by its `parse` or `is_auth_failure`, or it
  reconnects every minute.
- **Prices are scaled per instrument** by the precision and multiplier
  the feed or master gives (Fyers `value / (10^precision * multiplier)`,
  Angel CDS 1e7), never a fixed /100. Check a CDS instrument against REST.
- **Count the broker's sockets per account** before adding an order
  socket: 5paisa allows one per session, so its orders are polled
  (`common::order_poll`). And verify "no push feed" against the broker's
  SDK before polling (Groww was polled for months, #2474).
- **A quote served from the feed** uses a short-lived socket per call,
  closed on every path, with a cap on reads at once (`motilal::data`,
  eight). A shared socket needs a subscriber count per instrument, or the
  first request to finish drops the tick another one waits for
  (AliceBlue, Pocketful on the web).

**Secrets**

- **No slice of a secret is logged either.** A JainamXTS token's first and
  last four characters passed the web's log filter (#2313). The secrets
  tests (`clean` in `tests/it/broker_nuvama/secrets.rs`,
  `brokers_direct_batch_b/secrets.rs`) look for the whole sentinel only;
  for a new broker also assert that no four-character window of it
  (`S.as_bytes().windows(4)`) appears, with a mixed-case sentinel whose
  windows no ordinary log text contains.

## Checklist

- [ ] Family chosen; family member = config + hooks only
- [ ] `Broker` impl: required methods, capabilities honest, `supported_exchanges` = web `plugin.json`
- [ ] Session hooks where needed: `begin_login`, `restore_session`, `on_logout` (idempotent, stops pollers)
- [ ] Registered in `BrokerRegistry::new()` and the registry test id list
- [ ] `catalog.rs`: `ALL_BROKERS`, `auth_type`, authorize URL, `extract_code`, state carriage, `configured_account` / `CLIENT_ID_BROKERS`, form fields
- [ ] Every book returns OpenAlgo symbols and web status strings
- [ ] The broker's empty answer read as an empty book for each book (one test per book, and the same answer on a 5xx is an error); nothing above debug for an empty read
- [ ] No write resent after a throttle text or code the broker does not document as a refusal before processing, a timeout or a dropped connection (one request in the fake; an HTTP 429 or Fyers' body code 429 as section 11 says); order ids kept as text and percent-encoded or shape-checked in a path
- [ ] One status map for the book and the stream (a book-only form only where the web adapter has one, as `zerodha::mapping::book_status`); a pending modify or cancel reads `open`
- [ ] On the Indian exchanges `instrument_type` only `EQ`, `FUT`, `CE`, `PE` or empty (index rows as section 11 says; `CRYPTO` as the web's `crypto-symbol-format.md`); no expiry sentinel; `name` never blank; `lot_size` in units per row
- [ ] History in IST, repaired, on the session grid, nothing outside the session; an empty window is a quick empty success
- [ ] Master contract fills every `SymToken` column, expiry `DD-MMM-YY`
- [ ] Nifty 500 check prints `NIFTY 500 COMPLETE`, on the parsed rows (`--rows-csv`) and on the stored master (`--db` of a dev_server data folder); NSE series suffixes stripped from `symbol`, kept in `brsymbol`
- [ ] Feeds via `BrokerFeed` on the shared manager (relay only for non-WebSocket transports); depth and order feeds as the broker offers
- [ ] Shared HTTP client; every error through `common::redact`; nothing secret in logs
- [ ] Fixtures under `src-tauri/tests/fixtures/brokers/<broker>/` with placeholders
- [ ] Unit mapping tests, HTTP round trip, secrets test (non-vacuous), feed parsing, forged-sign-in cases
- [ ] `catalog::sign_in` right for the broker (the broker page follows it), a `setup_guide.rs` entry, `BrokerTOTP.tsx` copy
- [ ] `fd-audit` skill run on the change; `verify` skill before claiming a control holds
- [ ] fmt, clippy `-D warnings`, the full `cargo test --locked` green
