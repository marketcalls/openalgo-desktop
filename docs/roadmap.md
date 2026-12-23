# Roadmap

What the next OpenAlgo Desktop releases will carry. Each item points at the OpenAlgo web pull request it follows (`#NNNN` is `marketcalls/openalgo#NNNN`).

The plan changes as the web changes. It is updated at each web sync, and each release's web sync record lands in [web-sync/](web-sync/). This page says what is planned, not what has shipped: shipped changes are in [CHANGELOG.md](../CHANGELOG.md).

Last updated 2026-12-17. Web triaged up to `e8f98bfda` (2026-12-17).

## Released

**1.0.12** (2026-12-09):
- Web fixes outside the Agent up to web `847a0f9cb`.
- The Dependabot updates.
- The first native Windows ARM64 build.

See [CHANGELOG.md](../CHANGELOG.md) and [web-sync/sync-2026-12-08.md](web-sync/sync-2026-12-08.md).

## 1.0.13: every web change since 1.0.12 except the AI Agent

**Released** on 2026-12-18. The release notes are the 1.0.13 section of [CHANGELOG.md](../CHANGELOG.md), and [web-sync/sync-2026-12-16.md](web-sync/sync-2026-12-16.md) records every web commit up to `93dd8287f`.

1.0.13 carries the web's changes since `847a0f9cb` that are not AI Agent work, together with the work left over from 1.0.12.

### Market timings

- **F&O closes at 15:45 (#2727).** From 7 December 2026 NFO and BFO trade until 15:45, and an index future or option stops at 15:30 on its own expiry day.
  - The calendar's seeded close moves from 15:40 to 15:45. A migration updates a stored 15:40 or 15:30 and keeps times an admin set by hand.
  - Sandbox mode settles an expiring contract at its own session's close.
  - OpenScript's `today` follows the contract's session.
  - The Market Timings page text is updated.

### Options analytics (#2765, #2766, #2767, #2768, #2769, #2770, #2772, #2773, #2774, #2775, #2719)

- **GEX:**
  - NIFTY and SENSEX gamma exposure no longer reads the lot size times too large: open interest the exchange already counts in units is not multiplied by the lot size again.
  - Gamma is priced off the forward.
- **MCX:**
  - A later-month MCX option is priced against the future of its own contract month, not the nearest one. This covers the option chain, `optionsymbol`, the synthetic future, Flow, the IV chart, straddles, the vol surface, Strategy Builder, OI Tracker, the scalping ladder and the strategy module.
  - MCX open interest is read in lots and valued at each contract's price unit in Strike Profile, Gamma Density, Max Pain and GEX.
- **Forward and IV:**
  - One stale ATM quote no longer sets every IV and Greek of an expiry. The forward is checked against the strikes around it, and the option chain names the forward it used (`forward_source`).
  - The IV smile, the vol surface and the IV chart solve IV off each expiry's own forward. The IV chart prices each candle off the forward its own call and put imply.
- **Expiry:**
  - IV no longer reads low in the last hour before expiry.
  - An NSE or BSE option stops having time value at 15:30, and after it an in-the-money stock leg reads delta 1.
  - An expired basket leg has no time value.
- **Reported values:**
  - An IV above 500 percent shows its real value. Inside the last day before expiry such an IV comes from a stale price, so it reads empty with a note.
  - With no call open interest the put-call ratio reads as a dash, not 0.
- **Tests:** the web's reference cases for Black-76, the normal distribution, put-call parity, the chain forward and the expiry close become desktop tests.

Several `/api/v1` answers change shape the way the web's do: the option chain, the synthetic future, Greeks and multi-leg Greeks.

### Brokers

- **Zerodha (#2706):** modifying an order to MARKET or SL-M sends market protection, so Kite no longer refuses it.
- **Fyers (#2735):**
  - Subscribe frames carry at most 100 symbols. A larger frame streams nothing.
  - A GTT MARKET leg is sent as a market leg.
  - Streaming is capped by the API plan: 100 symbols on Standard and 5,000 on Prime, with a message that names the plan. The desktop already paces requests by plan.
- **Nubra (#2798):**
  - Master contract: indices typed EQ as on the web, each segment checked, and the newest listing of a duplicate symbol kept.
  - History:
    - 1-second candles fetched a day at a time and daily candles in 10-year chunks.
    - Open interest on F&O candles.
    - An empty window reads as empty, not an error.
    - Candles before the open and after the close are trimmed.
  - The index quote's previous close.
  - Feed: F&O and MCX index-channel names, and timestamps in milliseconds.
- **Nubra (#2810):**
  - NIFTY, SENSEX and the other indices stream again, under the short name from the symbol master; Nubra refuses the display name.
  - Margin in rupees: Nubra states it in paise, and it read 100 times too large.
  - Token-free logs: Nubra's code logs no session token, now held by a test. The web's other websocket fixes were already the desktop's, or do not apply (the desktop feed never subscribes greeks).

### Orders, sign-in and the API Key page

- **Semi-Auto (#2702):** an order mode that cannot be read, or a stored mode that is neither Auto nor Semi-Auto, refuses the order. Before, only a database error refused it. The status codes follow the web's.
- **API Key page (#2699):** Regenerate and the Auto / Semi-Auto switch act on the signed-in account with the web's new request format. A request that names another account is refused.
- **Select Broker (#2682):** a broker session the broker has ended offers Login again instead of a dead Open Dashboard.

### Remote MCP, alerts and the look of sandbox mode

- **Remote MCP (#2734):**
  - Built: order placement through Remote MCP is off by default. An AI client on another computer or through the tunnel can read but not place, change or cancel orders until the trader turns on "Allow order placement through Remote MCP" (Admin, Remote MCP). AI clients on this computer keep following "Allow order placement", as before.
  - Existing installs keep remote order placement on only where Remote MCP was on with order placement allowed, as the web keeps an existing setup; every other install starts with it off. The kill switch turns it off too.
  - With order placement switched off, the order tools are left out of the tool list.
  - A refused call answers in the web's format and is recorded as `order_placement_off`.
  - The web's OAuth client fixes (#2711, #2712) do not apply: on the desktop every token is created by the signed-in trader on the API Key page.
- **WhatsApp (#2781):** when WhatsApp logs OpenAlgo out, the trader is told once on the other alert channels (Telegram, Slack, Discord). The web's Inbox notice comes with the Agent in 1.0.16.
- **Sandbox mode colours (#2743):** in sandbox mode (analyzer mode) the dark styles apply again. Today the app falls back to light-mode colours on the dark sandbox theme.

### Left over from 1.0.12

- A market-data fix: a price subscription taken while a broker session changes is no longer kept until the next session change. It was held back from 1.0.12 for review and a soak.
- The same kind of race in the market data feed on port 8765.
- A test that is timing-sensitive under load: the upgrade test that checks every secret stays readable.

### CI

- A job GitHub could not find a runner for is run again automatically (web #2742).
- A failed Ubuntu package install is retried once.

### Not carried in 1.0.13

| Web change | Why |
| --- | --- |
| A newer release shown in the dashboard header (#2778) | The desktop has its own updater. An alert-channel notice of a new version is a possible later addition. |
| The web's evals framework (#2696) and its Python test and CI changes (#2739, #2745, #2747, #2752, #2790, #2791, #2796, #2801) | The web's Python test setup. The desktop takes the reference cases only (#2719, above). |
| Docker and nginx changes (#2713, and the Docker parts of #2787 and #2799) | The desktop is not deployed with Docker. The engine changes in #2787 and #2799 go to 1.0.16 with the Agent. |
| The web's design standard and UI audit (#2697) | Kept as a reference for screens ported from the web. |
| Release chores (2.0.4.2) and the web's coding-rules docs (#2793) | Web only. |

## 1.0.14: OpenAlgo Desktop on your own server

**Released 2026-12-23** on a2755e424. Every phase below is built, reviewed (a security review of the whole change and an independent correctness review, findings fixed or listed under 1.0.15) and merged for integration, with the version set to 1.0.14; the release is still to come. The release notes are the 1.0.14 section of [CHANGELOG.md](../CHANGELOG.md); the web commits up to `123499819` are recorded in [web-sync/sync-2026-12-20.md](web-sync/sync-2026-12-20.md), with the web's v3 look left for 1.0.15.

Decided by the maintainer on 2026-12-17: 1.0.14 is the server build, and the Agent work planned for 1.0.14 moves to 1.0.15. Decided on 2026-12-18: Linux and Docker, like OpenAlgo web's server install; OpenScript live runs on an embedded JavaScript engine instead of headless Chromium; locked after restart stays; `openalgo-server` on GHCR; product identity `server`; Docker and web security requirements binding on the plan. The plan is [server-build.md](server-build.md).

A trader installs OpenAlgo Desktop on their own Linux server (Ubuntu 22.04 or newer, Debian 12 or newer; tested on Ubuntu 22.04 and 24.04, Debian 12 and 13), natively or in Docker, and opens it in a browser on their own domain over HTTPS, as with OpenAlgo web's server install. The same repository and the same release tag make the desktop installers, a server `.deb` for x64 and ARM64, and a Docker image for both (`ghcr.io/marketcalls/openalgo-server`, signed). Docker also lets a Windows or macOS host run it; on the trader's own computer the answer stays the desktop app, so no Windows or macOS server package is planned. The desktop app does not change.

The architecture is one headless instance per trader: the same Rust crate built without Tauri as `openalgo-server`, nginx and Let's Encrypt in front, one systemd instance per trader (`openalgo@<name>`), each with its own data folder and ports. After a restart the vault stays locked until the trader signs in, as on the desktop.

### Phase 1: it runs without a window

- `desktop` and `server` Cargo features: Tauri, its plugins and `webkit2gtk` become optional, so the server build needs no GTK or WebKit; the ngrok tunnel and the LAN toggle are not compiled into it.
- The `openalgo-server` binary (`serve`, `setup`, `reset`, `config`, `status`, `status --health`), grown from `examples/e2e_server.rs`, stopping cleanly on SIGTERM.
- A keystore for the server that never touches the OS keychain.
- OpenScript live runs on the same TypeScript engine (`openalgo-script` 0.9.0) embedded in the process through QuickJS, one runtime and one thread per run, with a memory limit and a time limit per run. The host supplies the few globals the runner uses, `Intl.DateTimeFormat` among them, and its requests go to the app's router in process. The openscript conformance suite runs through it in CI, so backtest and live still run the same engine. No browser anywhere.

### Phase 2: safe on the internet

- A trusted proxy: behind nginx each visitor is their own caller for rate limits, sign-in budgets and bans, instead of everyone sharing one identity, and never "this computer" (Remote MCP included). The session cookie is `Secure` on the https domain.
- Web hardening: HSTS, `Permissions-Policy` and the existing security headers from the app as well as nginx, a CSP without loopback, and only the configured domain answered.
- The account created on the site's setup form by the first visitor, as on OpenAlgo web (maintainer, 2026-12-22), with a one-time setup link as an opt-in per instance (`--setup-link`, `openalgo-ctl setup-link`) so nobody on the internet can claim a fresh server, or over SSH; start fresh from the command line; two-factor sign-in optional and off by default, turned on from Profile after the password (maintainer, 2026-12-21).
- Server wording on the pages: Server Settings shows the bind host, ports and domain read-only; no LAN toggle or ngrok tunnel.
- Times on a UTC server: the four places that still read the computer's own time zone (alert times, the Telegram chart's dates, Groww's order reference date, system information) move to IST.
- A line in the server's log when it has restarted and waits for a sign-in (the keys to the trader's Telegram, Slack and Discord are locked until then).

### Phase 3: ship it

- The `.deb` (Ubuntu and Debian) and a systemd template unit with hardening.
- `install.sh`, `install-multi.sh`, `update.sh` (with rollback), `change-domain.sh` and `openalgo-ctl`, asking what the web's installers ask.
- The Docker image (x64 and ARM64, distroless, user 1000, read-only root, no capabilities), compose with ports on `127.0.0.1` only and resource limits, and `install-docker.sh`; published to GHCR with GitHub's own token, signed with cosign, with SBOM and provenance.
- CI jobs for both builds on Linux, gated by `ci-ok`: the server build and tests on x64 and ARM64, the conformance suite, install smoke on Ubuntu and Debian, the container checks (hadolint, Trivy, the hardening test), and a web scan (headers, cookies, Host refusal, anonymous routes, OWASP ZAP baseline); the release publishing both `.deb`s and the image digests.
- A security review: the `security-audit` skill and an independent review, findings fixed before release.
- The install guide and a user guide chapter.

Estimate: 34.5 to 56 Claude hours ([server-build.md](server-build.md#estimate)). Open questions for the maintainer are listed at the end of [server-build.md](server-build.md#open-questions-for-the-maintainer).

### Web changes since `93dd8287f`, outside the Agent

- **Telegram (#2789):** the bot comes back after a restart even when Telegram cannot be reached at start, with the test fix in #2830. A server restarting at night makes this matter more.
- **From the 2.0.4.3 cleanup (#2792), the parts outside the Agent:**
  - Market timings and the session window counted from IST midnight on a server whose clock is not IST, and the admin Market Timings page in IST.
  - Currency (CDS, BCD) expiry at 12:30 in the Strategy Builder's fallback and the straddle chart.
  - No false gamma flip where every gamma rounds to zero.
  - No-tick prices (CRYPTO, GLOBAL_INDEX) read to twelve significant digits.
  - The premium chart's per-bar log lines at DEBUG.
- **Test reference cases:** the web's new market timings and Nubra margin tests (#2824, #2813), and the CI flakes fixed in #2818 where the desktop has the same test.

## 1.0.15: the web's new look

Decided by the maintainer on 2026-12-23: every screen matches OpenAlgo web's v3 look, and every merged web change outside the AI Agent is carried. In progress.

- **The v3 look** (OpenAlgo web 701f3032f, with aa42fcee4, eeb62c7a5 and 93e2b1fb2): the side rail, the status strip, the Live light, Live dark and Analyzer looks, the bundled fonts, and the phone and tablet layouts. Signing in to several brokers keeps the desktop's own flow, and desktop-only screens take the new look too. The Agent's pages get the new frame and colours, and their new layout with the rest of the Agent in 1.0.16.
- **Web changes after e82472bb4:** listed under "Left from 1.0.14" below (Nubra, Upstox, Dhan and Fyers).
- **Desktop issues:** #271 (Zebu SENSEX and BANKEX), #261 (Fyers charts), #260 (a blank window on macOS 12), #262 (Amibroker live data), #253 (a resting stop after its position closes), #250, #251 and #252 (XTS and Noren).
- **Desktop pull requests to review:** #267, #243 and #229.
- **Open web pull requests** are carried once they are merged on the web.

### Also in 1.0.15

- Follow-ups found while building 1.0.13 ([web-sync/sync-2026-12-16.md](web-sync/sync-2026-12-16.md#left-open-for-a-later-release) has the detail):
  - Nubra's margin answer leaves out the order's charges (`total_charges`), which the web's carries: the shared margin reply has no field for them.
  - The server half of #2682: end a stored broker session the broker definitely refused, never on a timeout or a server error. It needs each of the 40 broker adapters to mark a definite session refusal apart from other failures.
  - Blocking work started from a request (health, account, sign-in, admin, watchlist and device routes) is not yet routed through `AppState::off_runtime`, so shutdown does not wait for it.
  - The Nubra feed-corpus glue still follows the web before #2798 and #2810; it is updated at the next move of the corpus pin.
  - The Fyers commit `72716df45` passes its tests only together with `91b25d3b6`; a bisect should step over it.
  - A Pocketful test that no access token reaches a log (`no_access_token_reaches_a_log`) failed once in a loaded run, likely a log-capture race.
- Left from 1.0.14 (the server build's reviews, 2026-12-20):
  - The installers' helper downloads pinned to the release tag (today `common.sh` comes from master).
  - The image tag `<major>.<minor>` on GHCR moves while the release is still a draft; it should move when the release is published, as `latest` does.
  - `update.sh` on a Docker host leaves `openalgo-ctl`, `common.sh` and the nginx files at the version of the last `install-docker.sh` run, and old images are never removed, so they fill the disk over time.
  - A damaged Historify file (`historify.duckdb`) stops the whole app from opening, with no window that says why, unless the damage is only a crash log it cannot replay. It should be moved aside and reported, as that log is, and any other failure to open the data should be shown in a window (`state.rs` `Stores::open`, `desktop.rs`).
  - An MCX option leaves the live expiry lists at 23:30 on its expiry day, also in the months the evening session runs to 23:55 (`options_service::cutoff`).
  - The P&L Tracker leaves out what it could not read without saying so: positions carried from earlier days when the position book fails, and a traded symbol whose candles fail. The page should say what is missing (the web does the same).
  - CSV files of the order book, trade book, positions and holdings write a negative number as text (`'-120.50`), because the guard against spreadsheet formulas takes the minus sign for one, and are named by the UTC date, so between 00:00 and 05:30 IST by the day before (the web does the same).
  - The four book pages replace the rows last shown with the error when a refresh fails; they should keep them and say when they were read, as the Health page does (PROD-PAR-01).
  - The **Strategies** panel: its Live or Analyzer badge says where a running strategy's orders go from the app's present mode, though a run keeps the side it was started on; and its note speaks of a hidden window and of quitting OpenAlgo on a server too.
  - Tests the scenarios of `docs/bdd` have none of (`@no-automated-test`), first the strategy kill switch closing an open run (`the_kill_switch_locks_and_flattens` has no open run), the daily loss limit over several runs, and the Telegram `/closeall` confirmation.
  - Two comments out of date: `order_router::should_route_to_pending` (the web refuses an order whose mode cannot be read since #2702) and `messaging/channels/notice.rs` (the Agent is in the app since 1.0.4).
  - `change-domain.sh` moves nginx to the new domain before it sets the app's own addresses: if that last step fails, neither domain works until the script is run again, and the second run overwrites the saved copy of the old site.
  - Web commits of 22 December that came after 1.0.14's cut: Nubra keeps an index's price and an option's open interest after the close (3256a8b5f; the desktop reads both from the feed, which goes quiet at 15:30, so its option tools show zeros or fail for Nubra in the evening), Upstox Plus accounts get 30-level depth (2031dab12), Dhan accounts on the Data APIs Pro plan get 200-level depth (4412057c8), and Fyers daily history asks for 366 days at a time (a5d06399a; the failure it fixes, on candles of two widths, the desktop does not have).
  - From the first install of the release (test server, Ubuntu 26.10, 2026-12-23): the installer can say "Another file in /etc/apt/apt.conf.d turns automatic updates off" when they are on, because `apt-config dump | grep -q` under `pipefail` counts the closed pipe as a failure (`setup_security_updates`; 6 of 10 tries). Read the output first, then match it, here and at the other pipes into `grep -q` in `server/install`.
  - The installer's last line says to open `https://<domain>/`, which is the home page; the setup form is two clicks on (Login, then Set up your account). Print `https://<domain>/setup`, and let the login page go straight to setup while there is no account, as OpenAlgo web's does.
  - Four open CodeQL alerts, none a weakness: three sit in the test module of `security/mod.rs` (move it to `security/tests.rs`, which the scan leaves out), one is the empty default of `text` in `device_auth/service/pages.rs`. `serde`'s yanked patch versions move with the next `cargo update`.
  - One system user per instance on multi-trader servers (today every instance runs as `openalgo`), and the compose file's fixed UID 1000 documented or made a choice.
  - CI hardening: every action pinned by SHA where some are still tags, and `persist-credentials: false` on checkouts.
  - Cloudflare in front of nginx: a ready `real_ip` include with Cloudflare's ranges (today the guide says how).
  - CoinDCX (from the 1.0.14 review): price snapshots asked for while more than 32 are in flight are dropped instead of queued, and a late first snapshot can briefly replace a newer live price; INR-margined futures are not shown, cancelled or closed (as on the web); a limited read also pauses orders on the same host, for up to 60 s; the feed corpus is worked by hand until its pin passes the web's CoinDCX adapter, with no case for the options stream.
  - Live basket legs and splits refuse fractional crypto sizes, which the web takes.
  - The Straddle PnL Simulator and its `/straddlepnl/api/lotsize` count whole lot sizes only, as the web's do, so a crypto straddle with a lot of 0.01 is simulated with 1; the Agent's lot figures read whole lots too.
  - A web write-up: OpenAlgo web sends the order book's rounded price back from Modify Order, and rounds the order ticket's price to two decimals, whatever the tick.
  - Proven sign-in sources (an address or browser that signed in in the last 30 days) are kept in memory; whether to keep them across a restart.
- Tauri 2.13, moved from 1.0.13 (maintainer, 2026-12-16) and with the rest of the old 1.0.14 plan to 1.0.15 (2026-12-17). The server build's Cargo features (1.0.14) are written against the Tauri now pinned; the upgrade then touches only the `desktop` feature. It is a library upgrade with no change a trader sees. It needs the Linux voice settings moved off the pinned `webkit2gtk` 2.0.2 and proven on Linux CI, and it rebuilds every Tauri crate, which costs hours on the build Mac while other work builds.

## 1.0.16: the AI Agent

1.0.16 carries the web's AI Agent work since the desktop's Agent first shipped in 1.0.4: about 130 web pull requests from #2567 to #2823. It was planned for 1.0.14 until the server build took that release (maintainer, 2026-12-17). On 2026-12-23 the maintainer moved it from 1.0.15 to 1.0.16, so that the web's new look ships first. The web-sync reports and the 1.0.14 changelog, written before that, still say 1.0.15.
- The 75 deferred in 1.0.12 are listed in [web-sync/sync-2026-12-08.md](web-sync/sync-2026-12-08.md#deferred-to-1013), under the heading "Deferred to 1.0.13". That heading was written before the Agent moved to a later release.
- The rest are web Agent work from 2026-12-08 onward. Those merged on 2026-12-15 to 2026-12-17: Antigravity as an engine (#2800, #2811, #2815), OpenCode 2 (#2803, #2812, #2819, #2823), Codex commands in a checked sandbox (#2820), one model menu (#2814), MCP Apps in chat (#2816), the icon row (#2795), engines in the Docker install (#2817), a chat deleted mid-answer (#2821), and the Agent parts of #2792 (Inbox resume, backup model carryover, Code routine chats, Run now, the /trading Assistant's model, switched-off skills, uploads, prompt wording).

It is one release in three parts, built in this order.

### Part 1: chat

- **The Agent's screens:**
  - Agent is a tab in the top bar, with one settings page.
  - The model picker sits in the chat header, with a rail of providers, Reasoning levels and a quick model for simple questions.
  - A new chat starts on the model last picked.
- **Using the chat:**
  - An answer outlives its page, and the pages follow server events instead of polling.
  - Type the next question while an answer runs, and send messages while the bot works.
  - Search past chats, answer with buttons, and see a context ring in the composer. Start fresh with Ctrl+Shift+K, or use dictation.
- **Cost and context:**
  - A usage ledger and a monthly spend limit for API models. Token usage shows only when switched on.
  - Long chats keep their earlier turns as a summary (auto compact).
  - Ceilings on what every request carries, and core tools listed with the rest reached by name.
- **Attachments and links:**
  - Attach images, text, PDF, Word, Excel and zip files.
  - Save a chart or card as a PNG or PDF.
  - Read a link from public addresses only.
- **Views:**
  - Interactive views on real data and live ticks.
  - Figures a tool read drawn as the chart their shape calls for.
  - Charts with an IST time axis and Indian numbers.
- **Connectors:**
  - Connector pages with per-tool permissions (Allow, Ask first, Blocked).
  - A checked two-step add, and OAuth sign-in for MCP servers.
  - A slow tool is waited for and never sent twice.
  - Images and videos from connectors show in the chat.

### Part 2: bots

- **Each bot:**
  - A panel, a sidebar menu, a shape and an animated mascot.
  - Archive and restore, rename, and save to or load from a file.
  - The built-in bot is a bot like any other.
- **What a bot keeps:**
  - Memory, recall of earlier chats, and noticing lasting facts.
  - A journal, skills and an edit history.
  - Skills, automations, alerts and chat links switch on and off per bot.
- **Trading:**
  - Bots trade in sandbox mode, and a bot's limits hold on every path into its chat.
  - Bots run commands only when the trader turns that on.
- **Automations:**
  - Check-backs, price and order watches.
  - Routines on a schedule to the minute, or started by a webhook or an OpenAlgo event, as Code, AI or Check then AI, with a daily AI limit.
  - An Automations page, and a bounded queue so routines never crowd out chats.
  - A scheduled routine trades on its own only when the trader switches it on, and the risk limits still apply.
- **Reports and chat apps:**
  - An Inbox for what needs the trader, and reports to the alert channels.
  - Talk to your bots from Telegram and WhatsApp.
- **More:** export and import everything; a backtesting skill; the /trading panel runs the default agent.

### Part 3: engines

The engine work needs a design note the maintainer approves before it is built.
- **Engines:** Claude Code, Codex and OpenCode as engines, and Sign in with ChatGPT.
- **The OpenAlgo bridge:** engines read OpenAlgo, and every order waits for the trader's approval.
- **Within a chat:** a backup model when an engine cannot answer, messages taken mid-answer, /context and /compact.
- **Safety:** an egress guard for the engines' own web tools, a safety test after each engine update, and saved agent keys sealed under the agent's own key.
