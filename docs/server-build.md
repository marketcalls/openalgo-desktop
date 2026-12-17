# OpenAlgo Desktop on an Ubuntu server: scope of the server build

A plan, not a feature that ships today. It describes how this repository
can produce, besides the desktop installers, a headless build that a trader
installs on their own Ubuntu server, natively or in Docker, and opens in a
browser on their own domain (`https://algo.example.com`). Written 17 December
2026 against 1.0.13. Nothing here changes the desktop app or its release.

**Decided (maintainer, 17 December 2026):** the server build is 1.0.14, and
the Agent work planned for 1.0.14 moves to 1.0.15 (`docs/roadmap.md`). The
architecture is the maintainer's diagram, "OpenAlgo Desktop as a web app on
Ubuntu: one repo, two builds": one headless instance per trader behind nginx
and Let's Encrypt, the shared `openalgo_desktop_lib` unchanged, a `desktop`
and a `server` Cargo feature, and three phases (it runs without a window;
safe on the internet; ship it). Where this document first proposed something
else, it now follows the diagram:

- **OpenScript live runs open the runner page in headless Chromium** (W4),
  not a Node.js process, so live runs execute the same page as today and
  backtest and live cannot drift.
- **Three phases**, not five ([Phasing](#phasing)).

[Gaps against OpenAlgo web](#gaps-against-openalgo-web) lists what the web's
server install does that this plan had not covered, and the review notes
folded into W4 and W5.

The installers, the Docker image and CI deliberately mirror OpenAlgo web's
(`install/install.sh`, `install/install-multi.sh`, `install/update.sh`,
`install/change-domain.sh`, `install/install-docker.sh`, `Dockerfile`,
`docker-compose.yaml`, `.github/workflows/ci.yml`), so a trader who has
installed the web on a server meets the same questions, the same nginx
layout and the same commands. Where this plan departs from the web, it says
so and why.

- [Summary](#summary)
- [Why this is a build, not a rewrite](#why-this-is-a-build-not-a-rewrite)
- [How OpenAlgo web is installed today](#how-openalgo-web-is-installed-today)
- [Goals and non-goals](#goals-and-non-goals)
- [Options considered](#options-considered)
- [Target architecture](#target-architecture)
- [Where the files live in this repository](#where-the-files-live-in-this-repository)
- [Scope in detail](#scope-in-detail)
- [What stays the same for the trader](#what-stays-the-same-for-the-trader)
- [Gaps against OpenAlgo web](#gaps-against-openalgo-web)
- [Security on the open internet](#security-on-the-open-internet)
- [The trader's install, end to end](#the-traders-install-end-to-end)
- [Estimate](#estimate)
- [Phasing](#phasing)
- [Open questions for the maintainer](#open-questions-for-the-maintainer)

## Summary

Some traders do not want a desktop app: they want OpenAlgo running on an
Ubuntu server all day and open it in a browser from anywhere, as they do with
OpenAlgo web. The desktop is already a browser pointed at its own server, so
the server version is the same Rust crate built without Tauri, as a headless
binary `openalgo-server`, behind nginx with a Let's Encrypt certificate, one
instance per trader.

One repository, one version number, one release tag, three kinds of
download:

| From the same tag | For |
| --- | --- |
| `.exe`, `.dmg`, `.AppImage`, desktop `.deb` (as today) | Traders on their own computer |
| `openalgo-server_<version>_amd64.deb`, `_arm64.deb` (new) | Native install on an Ubuntu server, through `install.sh` |
| Docker image `marketcalls/openalgo-server:<version>` for amd64 and arm64 (new) | Docker on any Linux server, through `install-docker.sh` |

Ubuntu 22.04 LTS and 24.04 LTS are the supported native targets. Docker
covers other distributions. Like the web image, the Docker image is built
natively for amd64 and arm64.

## Why this is a build, not a rewrite

What the code already does, checked against 1.0.13:

- **The Rust process owns everything.** `lib.rs`: "The Tauri window is a
  browser pointed at that server." The axum server on `127.0.0.1:5000` serves
  the React app (embedded with `rust-embed`, `server/spa.rs`), `/api/v1`,
  Socket.IO, `/mcp` and the broker callbacks; the feed listens on `:8765`.
- **The frontend talks HTTP and Socket.IO only.** Tauri `invoke` is limited to
  eight shell commands (`commands::handler`: `startup_status`,
  `retry_server`, `restart_server`, `open_external`, `reset_account`,
  `start_fresh`, `window_proof`, `restart_to_update`). `src/lib/desktop.ts`
  already works in a plain browser tab, and the pages that need the shell
  (`ResetAccountCard`, `StartFreshCard`, `UpdateNotice`, voice) already check
  `isDesktopShell()`.
- **Only five Rust files import `tauri`:** `lib.rs`, `commands/mod.rs`,
  `commands/quit.rs`, `updater.rs` and `trading/runner/window.rs`. One more
  file uses `webkit2gtk` (the voice settings of the main window).
- **A windowless server already runs.** `examples/dev_server.rs` and
  `examples/e2e_server.rs` start `AppState`, the HTTP server and (in the e2e
  one) Flow, monitors and webhooks with no window, and stop on SIGTERM.
- **A public address is already understood.** `ServerConfig::host_server`
  is the configured public origin; the browser origin check
  (`server/origin.rs`), the DNS-rebinding guard
  (`server::middleware::host_allowed`) and the feed's handshake policy
  (`feed/server/mod.rs`, `public_host`) already accept exactly that host.
  `websocket_url` is configurable. The ngrok tunnel already proves broker
  callbacks on a public HTTPS address.
- **The OpenScript runner already has a host abstraction.**
  `trading::runner::host::RunnerHost` (`open`, `close`, `open_count`) is
  implemented by the hidden Tauri window today and by `RecordingHost` in
  tests. All order logic for a live run is Rust (`trading/runner/`), not in
  the page.
- **Charts for Telegram need no browser.** The web image installs Chromium
  for Telegram `/chart`; the desktop draws those PNGs natively (`font8x8`).
  The server build still carries a headless Chromium, but for OpenScript
  live runs only (W4).
- **Migrations run at open.** `AppState::open_upgrading` migrates the data
  folder on start, so there is no separate `migrate_all.py` step as on the
  web.

## How OpenAlgo web is installed today

The reference this plan mirrors, read from the web repository.

### Native: `install/install.sh`

- **Run as** `sudo ./install.sh` after `wget` from
  `raw.githubusercontent.com/marketcalls/openalgo/main/install/install.sh`.
  Writes its log to `install/logs/install_<timestamp>.log`.
- **Asks:** switch the server to IST (only when it is not), the domain
  (a three-label name is treated as a subdomain), Remote MCP on or off and,
  if on, whether AI clients may place orders, fail2ban for SSH, bubblewrap for
  the agent's sandbox. It never asks for a broker or an email: brokers are set
  up in the UI, and the certbot email is derived (`admin@<domain>`).
- **Does:** detects the distribution from `/etc/os-release` (apt, dnf or
  pacman families); adds a 3 GB swap file below 2 GB of RAM; full package
  upgrade; installs Python, nginx, certbot and uv; clones the repository to
  `/var/python/openalgo`; builds a venv; writes `.env` from `.sample.env`
  with `APP_KEY` and `API_KEY_PEPPER` from `secrets.token_hex(32)`,
  `HOST_SERVER=https://<domain>`, `WEBSOCKET_URL=wss://<domain>/ws`,
  `TRUST_PROXY_HEADERS=TRUE`; an existing `.env` is never overwritten.
- **nginx:** a temporary port 80 site for the certbot challenge, then the
  final site: port 80 redirects to 443 (with explicit `/ws` redirects); TLS
  1.2 and 1.3, `ssl_stapling`, session tickets off; `X-Frame-Options DENY`,
  `nosniff`, HSTS two years; `location = /ws` and `/ws/` to `127.0.0.1:8765`
  with the upgrade headers, 86400 s timeouts and buffering off;
  `/socket.io/` and `/` to the app (a unix socket), `/` with
  `proxy_set_header Connection ""` (web issue #1807: forcing the upgrade
  header on plain requests broke keep-alive) and 300 s timeouts. A `map`
  keeps `/(strategy|flow|chartink|agent)/webhook/` out of the access log,
  because the URL carries the secret. `/mcp`, `/oauth/*` and
  `/.well-known/oauth-*` go through `/`.
- **Firewall:** `ufw default deny incoming`, allow ssh and `Nginx Full`.
- **systemd:** `/etc/systemd/system/openalgo.service`, `User=www-data`,
  gunicorn with one eventlet worker on the socket, `Restart=always`,
  `RestartSec=5`. No sandboxing options.
- **Permissions:** `.env` 600, `keys/` 700, the tree owned by the web user.

### Native, several traders: `install/install-multi.sh`

N instances on one server, apt only. Instance `i` lives in
`/var/python/openalgo-flask/openalgo<i>`, service `openalgo<i>`, Flask port
`5000+i-1`, WebSocket `8765+i-1`, one domain and nginx site each, its own
database files and cookie names.

### Upgrades and domains: `update.sh`, `change-domain.sh`

- `update.sh` finds the install, stops the service, copies the databases to
  `db/backup_<timestamp>/`, `git stash` and `git pull`, reports keys missing
  from `.env`, reinstalls packages, runs `upgrade/migrate_all.py`, starts the
  service and checks it is active after 3 seconds. No automatic rollback.
- `change-domain.sh` backs up `.env` and the nginx site, rewrites the domain,
  gets a certificate (restoring the backups if certbot fails), rewrites the
  site and reminds the trader to change the broker's redirect URL.
- `switch-worker.sh` refuses to restart the service between 09:00 and 23:30
  IST without `--force`, health-checks after the restart and rolls back.

### Docker: `Dockerfile`, `docker-compose.yaml`, `install-docker.sh`

- **Image:** three stages on Debian 13 (trixie): a Python builder, a
  `node:22` frontend builder, a `python:3.12-slim-trixie` runtime with tzdata
  (IST), Chromium and a non-root `appuser` pinned to **UID and GID 1000**
  (web issue #1394: a UID mismatch on ARM64 locked the container out of its
  `.env`). `EXPOSE 5000`, `CMD ["/app/start.sh"]`, no `HEALTHCHECK` in the
  image.
- **Compose:** one service `openalgo`, ports 5000 and 8765, six named volumes
  (`db`, `log`, `strategies`, `keys`, `tmp`, `home`), the host `.env`
  bind-mounted with `create_host_path: false`, healthcheck
  `curl -f http://127.0.0.1:5000/auth/check-setup` every 30 s with a 40 s
  start period, `restart: unless-stopped`.
- **`start.sh`:** checks `.env`, can generate it from the environment for
  Railway and Render, refuses known-leaked keys, runs migrations, starts the
  WebSocket proxy as a second process and then gunicorn.
- **`install-docker.sh`:** asks the domain and the certbot email, installs
  nginx, certbot, ufw and Docker (`get.docker.com`), clones to
  `/opt/openalgo`, writes a compose file that publishes **only on
  `127.0.0.1`**, runs **nginx on the host** (same layout as the native site,
  plus `limit_req` of 50 r/s on `/api/` and 10 r/s on `/`), certbot with a
  reload hook, and installs `openalgo-status`, `-restart`, `-logs` and
  `-backup`.
- **Several traders in Docker:** `install-docker-multi-custom-ssl.sh`, one
  folder, compose project and port pair per domain under
  `/opt/openalgo/<domain>/`, ports kept across updates, wildcard or custom
  certificates, `stop_grace_period: 45s`, and `openalgo-ctl`.
- **Published** as `marketcalls/openalgo` on Docker Hub, tags `latest` and
  the short commit SHA, built by `ci.yml`.

### CI: `.github/workflows/ci.yml`, `security.yml`

- Backend lint and tests on Python 3.12 to 3.14, a real gunicorn boot test,
  worker-model tests on Windows, macOS and ARM64, frontend lint, React
  Doctor, build with a size budget, Vitest, Playwright.
- `docker-build` on **native runners** (`ubuntu-latest` for amd64,
  `ubuntu-24.04-arm` for arm64, no QEMU), Buildx with the GitHub Actions cache
  per architecture. On a pull request the image is loaded and tested inside
  (a chart render, engine and sandbox tests), never pushed. On `main` each
  architecture is pushed by digest and tested again.
- `docker-manifest` waits for the build and the backend jobs, merges the two
  digests with `docker buildx imagetools create`, tags `latest` and the SHA,
  and runs Trivy (report only).
- `security.yml` weekly: Bandit, pip-audit, npm audit, all report only.
- `ci-runner-retry.yml` re-runs jobs that never got a runner.

### Lessons from the web worth keeping

1. Never overwrite an existing configuration or data folder on reinstall.
2. Keep webhook URLs out of nginx access logs.
3. `Connection ""` on plain requests, upgrade headers only on `/ws` and
   `/socket.io/`.
4. Pin the container user to UID 1000.
5. Publish container ports on `127.0.0.1` only; nginx is the way in.
6. Refuse a restart during market hours without `--force`.
7. Back up the databases before every upgrade.

Where the web's scripts fall short, this plan does better: systemd hardening
(the web unit has none), `client_max_body_size` set to the app's own limit
(the web leaves nginx's 1 MB default), an upgrade that rolls back on a
failed health check, semantic version tags on the image, and the renamed
nginx site found by `change-domain.sh` (the web looks for `<domain>.conf`
while `install.sh` writes `openalgo.conf`).

## Goals and non-goals

Goals:

1. A trader runs one script on a fresh Ubuntu server, answers the same few
   questions as the web's installer, and uses every screen of OpenAlgo
   Desktop in a browser over HTTPS on their own domain.
2. The same, in Docker, with one script.
3. `/api/v1`, the feed, MCP and webhooks keep the web compatibility contract
   unchanged; only the base URL changes (`https://<domain>`,
   `wss://<domain>/ws`, as on the web).
4. The desktop app, its installers, its release and its behaviour do not
   change.
5. One repository: every fix in brokers, sandbox, orders, strategy, Flow, the
   Agent or the UI lands in all three downloads at once.
6. Safe to expose to the internet: every per-caller control (rate limits,
   sign-in budgets, bans) works per visitor, not per proxy.
7. CI proves on every pull request that the server build compiles, passes
   its tests, installs, starts and signs a trader in, natively and in Docker,
   on amd64 and arm64.

Non-goals (first release):

- More than one trader per process. One instance is one trader, as one
  desktop install is. Several traders on one server run several instances,
  as with `install-multi.sh`.
- Native installs on RHEL, Fedora, Arch or Raspberry Pi OS (Docker covers
  them; Raspberry Pi stays unsupported, CLAUDE.md).
- Railway, Render or other platforms that configure through environment
  variables (the web's `start.sh` cloud mode).
- Unlocking the key vault without the trader's password after a restart.
- A Rust OpenScript engine (CLAUDE.md: not until a cross-engine conformance
  corpus exists).
- Portainer or other extras of the web's multi-instance Docker installer.

## Options considered

| Option | For | Against | Verdict |
| --- | --- | --- | --- |
| **A. Headless build of the same crate, one instance per trader, nginx in front, native `.deb` and Docker image** | Keeps the single-user security model, the order-path invariants and the web contract. One repo. Small, contained Rust changes; the rest is packaging that mirrors the web. | The work in this document. | **Recommended** |
| B. One multi-user server for many traders | One process to run | The key vault, sessions, one-broker lock, `live_owner` order ownership and the sandbox all assume one user. A rewrite of the security model, and one breach exposes every account. | Rejected |
| C. The desktop app on the server under Xvfb and noVNC | No code change | A full desktop and WebKit per trader, a remote screen instead of a web page, no HTTPS sign-in, heavy. | Rejected |
| D. Desktop at home with the built-in ngrok tunnel | Works today | The trader's computer must stay on; the live feed is not reachable through the tunnel (`reachable_from_network` is false). Not a server. | Stays available, not an answer |
| E. The native installer clones the repository and builds on the server, as the web's does | Same as the web | A Rust release build of this crate needs a toolchain, several GB of RAM and a long build on a small VPS. | Rejected: install the prebuilt, checksummed `.deb` from the release |

## Target architecture

```
Trader's browser, phone, SDK, TradingView, Amibroker, MCP client
        |  https://algo.example.com      wss://algo.example.com/ws
        v
nginx on the host + Let's Encrypt  (ufw: 22, 80, 443 only; HSTS)
   /ws, /ws/       -> 127.0.0.1:8765   (feed, upgrade, 86400 s)
   /socket.io/     -> 127.0.0.1:5000   (upgrade, 86400 s)
   /               -> 127.0.0.1:5000   (Connection "", 300 s)
        |
        +-- native:  openalgo@<instance>.service  (user openalgo)
        |              /usr/bin/openalgo-server serve --data /var/lib/openalgo/<instance>
        |
        +-- Docker:  container openalgo-server, ports published on 127.0.0.1 only,
                       volume openalgo_data:/data, user 1000:1000

openalgo-server = openalgo_desktop_lib built with feature "server" (no Tauri, no WebKit)
   axum HTTP (UI, /api/v1, Socket.IO, /mcp, callbacks, webhooks) + feed :8765
   services, brokers, sandbox, strategy and RMS, Flow, Agent, Telegram, WhatsApp
   OpenScript live runs: the runner page in one headless Chromium, a tab per run (ChromiumHost)
   data folder: openalgo.db, logs.db, sandbox.db, DuckDB, openscript/, openscript_logs/
```

The desktop build is unchanged: the Tauri window loads the same server on
`127.0.0.1:5000`.

## Where the files live in this repository

```
Dockerfile                          # at the root, as on the web
docker-compose.yaml                 # reference compose for a local or manual run
.dockerignore
server/
  README.md                         # the install guide, linked from docs/INDEX.md
  install/
    install.sh                      # native, one instance
    install-multi.sh                # native, several instances
    install-docker.sh               # Docker, one or several instances
    update.sh                       # native and Docker upgrades with rollback
    change-domain.sh
    openalgo-ctl                    # list, status, logs, restart, backup, setup
    lib/common.sh                   # logging, prompts, distro checks, nginx and certbot helpers
  nginx/openalgo.conf.template
  systemd/openalgo@.service
  deb/                              # postinst, prerm, conffiles for cargo-deb
src-tauri/src/bin/openalgo-server.rs
src-tauri/src/trading/runner/chromium.rs
.github/workflows/server.yml        # server CI jobs, called from ci.yml and gated by ci-ok
```

## Scope in detail

Thirteen work items. Each lists what changes, the files, what "done" means
and the tests.

### W1. Two Cargo features: `desktop` and `server`

**What.** Make everything that needs a window optional, so the server build
links no Tauri, GTK or WebKit and installs on a minimal Ubuntu server.

- `Cargo.toml`: a `desktop` feature (in `default`, with `custom-protocol` and
  `runner-window`) that turns on `tauri`, `tauri-plugin-shell`,
  `tauri-plugin-dialog`, `tauri-plugin-updater` and, on Linux, `webkit2gtk`;
  each becomes `optional = true`. A `server` feature for the server-only
  code (W2, W4). `tauri-build` in `build.rs` runs only with `desktop`.
- `lib.rs`: `run()`, `setup`, `open_main_window`, `enable_voice_webview`,
  `set_runner_host`, `on_run_event` behind `#[cfg(feature = "desktop")]`.
  `start_services` and `init_logging` move where both builds call them
  (they use no Tauri type except `tauri::async_runtime::block_on`, which
  becomes a plain Tokio runtime in the server).
- `commands/` and `updater.rs` behind `desktop`. `main.rs` behind `desktop`;
  the server has its own binary (W2).
- `keyring` (the earlier builds' keychain, read once for key migration) is
  not needed by a fresh server install: optional, `desktop` only (W3).

**Done when.** `cargo build --no-default-features --features server` succeeds
on Ubuntu 22.04 with no `libwebkit2gtk`, `libgtk-3` or `libayatana` packages
installed, and `cargo tree --no-default-features --features server` shows no
`tauri`, `wry`, `webkit2gtk` or `gtk`. The default build has the same feature
set as today.

**Tests.** CI builds, tests and runs clippy for both feature sets (W12). The
code-health gate passes for both (`#[cfg]` adds no `#[allow]`).

### W2. The `openalgo-server` binary and its command line

**What.** `src-tauri/src/bin/openalgo-server.rs` (`required-features =
["server"]`), grown from `examples/e2e_server.rs` with production options:

```
openalgo-server serve  --data <dir> [--http 127.0.0.1:5000] [--ws 127.0.0.1:8765] [--trusted-proxy <addr>]
openalgo-server setup  --data <dir>     # create the login account (W6)
openalgo-server reset  --data <dir>     # start fresh after a forgotten password (W6)
openalgo-server config --data <dir> set host_server https://algo.example.com
openalgo-server config --data <dir> set websocket_url wss://algo.example.com/ws
openalgo-server status --data <dir>     # version, ports, locked or unlocked, broker connected
openalgo-server mcp    ...              # the existing stdio MCP server, unchanged
```

- `serve` opens `AppState::open_upgrading` with `OpenOptions` for the server
  (system clock, every broker, the keystore of W3), takes the
  `DataFolderLock`, then starts what the desktop's `start_services` starts:
  session expiry, monitor, health, wake, the HTTP server, strategy,
  OpenScript schedules, Chartink, the Agent catalogue refresh, the feed.
  Sets the runner host to `ChromiumHost` (W4).
- Stops cleanly on SIGTERM and SIGINT through `AppState::shutdown` (owned
  tasks aborted, runs paused, listeners closed), as the desktop does at quit,
  within 45 seconds (the web's `stop_grace_period`).
- Logs to standard output with `log_filter(false)`; journald or
  `docker logs` stores them. No ANSI colours when not a terminal.
- `config` writes the server settings that the installers need into
  `openalgo.db` while the server is stopped (the data-folder lock enforces
  it). It takes no secret: no broker key, password or API key is ever a
  command-line argument.
- No `.env` file, as on desktop. The installers write flags into the
  systemd unit's per-instance file or the compose `command:`, and settings
  through `config`.
- A port already in use is reported on standard error with the fix, and the
  process exits non-zero so systemd and Docker show it.

**Done when.** `openalgo-server serve --data <empty dir>` on Ubuntu serves the
first-run page at `http://127.0.0.1:5000`, `/api/v1/ping` answers the web's
503 locked envelope, and SIGTERM ends it within 45 seconds with no "task
still running" in the log.

**Tests.** An integration test that starts the binary on a temporary folder,
waits for the listener, calls `/api/v1/ping` and sends SIGTERM (Linux only).
Unit tests for argument parsing and for `config` refusing to run while a
server holds the folder.

### W3. The keystore on the server

**What.** The desktop passes `KeyringStore` (the OS keychain) only so that
installs from earlier builds can move their keys into the vault once
(KEY-01, `docs/port/no-keychain.md`). A server has no earlier build and
usually no Secret Service on D-Bus, where `keyring` could hang or fail.
The server passes a keystore that holds nothing (`MemoryKeyStore` or a new
`NoKeyStore`), so legacy migration never runs. The vault itself is
unchanged: keys wrapped with Argon2id(login password) in `openalgo.db`.

**Done when.** A server start makes no D-Bus call (`strace -f -e connect`
shows no `/run/user/*/bus`), and sign-in unlocks the vault as on desktop.

### W4. OpenScript live runs without a window: `ChromiumHost`

**What.** Today each live run is a hidden Tauri window loading
`/openscript-runner.html#run=<id>&token=<secret>`. The page uses only
`fetch`, `setTimeout`, `location.hash`, an optional `navigator.locks` and
`document.title` (`src/runner/main.ts`, `transport.ts`). The server build
opens the same page in headless Chromium (the maintainer's architecture):
no new entry point, the same bundle and engine as the desktop window, so
backtest and live cannot drift.

- `trading/runner/chromium.rs` (feature `server`): `ChromiumHost`
  implements `RunnerHost`. It starts **one** headless Chromium process for
  the instance on first use, with a fresh temporary profile, no extensions,
  no sync, no first-run, and `--remote-debugging-pipe` (a pipe, never a
  debugging port). `open` creates one target per run and navigates it to the
  runner page over the pipe; `close` closes that target; `open_count` counts
  live targets. When the last run closes, the browser exits. One browser with
  a tab per run, not one browser per run, because each Chromium process costs
  100 to 200 MB.
- **The run token never appears in a command line.** The URL with its
  `#token=` is sent over the DevTools pipe (`Target.createTarget`), so `ps`
  shows nothing secret. The pipe is the process's own file descriptors 3
  and 4; nothing else can reach it.
- **A crash is a stopped page.** A target or browser that exits ends its runs
  the same way a page that stops answering does today; the next start
  launches a new browser. A browser that does not start (missing, wrong
  architecture) refuses the start with a trader's sentence (below).
- **Where Chromium comes from.**
  - Docker (Debian trixie): `apt install chromium`, as the web's image does,
    on amd64 and arm64.
  - Native Ubuntu: Ubuntu ships Chromium only as a snap, which does not run
    under the service's `ProtectHome` and `PrivateTmp`, and Chrome for
    Testing has no Linux arm64 build. The `.deb` therefore bundles a pinned
    `chrome-headless-shell` for amd64 and a pinned headless Chromium for
    arm64 (Playwright publishes both, BSD-licensed), under
    `/usr/lib/openalgo-server/chromium/`, with its checksum in the build.
    About 100 MB more per package. This is the cost of the diagram's choice
    and is open question 6.
- `NO_HOST_MESSAGE` (`trading/runner/mod.rs`) says "Start OpenAlgo Desktop
  normally", which is wrong on a server: the server build gets its own
  sentence for when the browser cannot start.

No order logic moves. The Rust runner keeps doing everything it does today:
bars every 10 seconds, order mapping, `force_live`, Action Center following,
unconfirmed orders, per-run books, Pause and Stop, schedules, logs
(`docs/openscript.md`). On the web the same job is done by a Python process
(`openscript_host`); here it was already Rust.

**Done when.** A sandbox run of a sample strategy started from `/trading` on
the server places the same orders, at the same bars, as the same run in the
desktop app, and a backtest of that script in the browser agrees with both.
`lsof -p <server pid>` and the browser's resident set are flat after 100
start and stop cycles (the `fd-audit` skill), and the browser is gone once
the last run stops.

**Tests.** The runner's Vitest suites run unchanged. A Rust test starts and
closes a `ChromiumHost` run against a stub browser that speaks the pipe
protocol (all platforms), and `server-test` runs one against the real
browser on Linux.

**Can wait.** Without W4 the server build has no runner host, and a live
start is refused with a sentence (`NO_HOST_MESSAGE`). Backtests, studies,
Flow, the strategy module, Chartink, the Agent and `/api/v1` are unaffected.

### W5. Behind a reverse proxy: one visitor is one visitor

**What.** `server/source.rs` classifies a loopback request that carries any
forwarding header as `Source::Tunnel`, one shared identity
(`PROXIED_CALLER`). Behind nginx every visitor is therefore the same caller:
one bad client spends everyone's rate limit (`server::ratelimit`), API-key
failure budget, sign-in budget and the feed's per-address connection cap
(`MAX_CONNECTIONS_PER_REMOTE_ADDRESS`), and a ban would lock out the trader.
The web solves the same problem with `TRUST_PROXY_HEADERS=TRUE`, which its
installers always set.

- A server-only flag, `--trusted-proxy <addr>`: when the socket peer is
  exactly that address, take the client address from `X-Real-IP`, which
  the nginx site **sets** to `$remote_addr` (and nginx overwrites
  `X-Forwarded-For` with `$remote_addr` too, rather than appending to what
  the client sent), so there is one value and nothing the client wrote
  survives. Behind Cloudflare, nginx's `real_ip` module sets `$remote_addr`
  from `CF-Connecting-IP` for Cloudflare's published ranges only. Any other
  peer: headers ignored, as today. Never on in the desktop build.
- Classify such a caller as a new `Source::Proxied(addr)`, **not**
  `Source::Lan(addr)`. `Lan` means a device on the trader's own network and
  carries what that grants (device sign-in, `reachable_from_network`, the
  LAN toggle's routes); a visitor from the internet is not one. Budgets,
  rate limits and bans treat `Proxied` per address as they treat `Lan`, and
  the availability-guarantees test gains its rows.
- **Docker.** Inside a container the app binds `0.0.0.0` and host nginx
  reaches it through the bridge, so the peer is the bridge gateway (for
  example `172.17.0.1`), not loopback. The compose file pins the network's
  subnet and gateway, and `install-docker.sh` passes that gateway as
  `--trusted-proxy`. Without it, every visitor would be one "device on the
  network".
- The same rule in `feed::server::handshake_source`, so HTTP and the feed
  see the same caller (the S-02, S-03, S-10 invariant of `source.rs`).
- `mark_cookies_secure` (`server/middleware.rs`): also mark the session
  cookie `Secure` when the request arrived for the `host_server` host and
  `host_server` is `https`.
- Account setup stays refused for every caller but `Source::Local` (W6).
- `reachable_from_network` in device discovery: true when `host_server` is
  https and `websocket_url` is a `wss://` address on that host, so OpenAlgo
  Mobile uses the live feed on a server.

**Done when.** Through nginx, natively and in Docker, two browsers on
different addresses have separate sign-in budgets and rate limits; a forged
`X-Forwarded-For` sent from any peer but the trusted one is ignored; the
session cookie carries `Secure` on `https://<domain>`.

**Tests.** Unit tests in `source.rs` for every combination (trusted peer,
untrusted peer, missing header, several entries, IPv6, the Docker gateway).
An HTTP test that a forged header from a non-trusted peer changes nothing.
The `security-audit` skill on the change.

### W6. Account setup, password reset and start fresh from the command line

**What.** `POST /setup` refuses every caller but this computer ("Create your
account on the computer where OpenAlgo Desktop is installed",
`server/routes/auth.rs`), and Start fresh and key migration need the desktop
window's proof (`security/window.rs`). On a server, "this computer" is the
SSH session. The web lets the first visitor of the domain create the
account; the desktop never has, and the server keeps that rule, so a fresh
server cannot be claimed by whoever opens it first.

- `openalgo-server setup --data <dir>` asks for user name, email and password
  on the terminal (no echo) and calls `AuthService::setup`. It refuses when
  an account exists. `install.sh` and `install-docker.sh` run it as their
  last step (`docker compose exec openalgo-server openalgo-server setup` in
  Docker). Until it runs, the web page says "Create your account on the
  server with `openalgo-ctl setup`" instead of the form.
- `openalgo-server reset --data <dir>` does what Start fresh does
  (`commands::start_fresh`): new keys; account, settings and history kept;
  broker keys, API key and TOTP to be set up again. It asks for a typed
  confirmation and the new password. The server must be stopped, which the
  `DataFolderLock` enforces.
- Both run as the service's user, so the files keep their owner and mode
  (`security/fsperm.rs`).

**Done when.** A fresh server cannot be claimed from the browser; `setup`
then sign-in in the browser works; `reset` followed by sign-in with the new
password works and the old broker keys are gone.

### W7. Frontend and wording for the server build

Small, because the pages already check `isDesktopShell()`.

- **Server Settings (`/settings/server`).** In the server build the bind
  host and ports come from the command line: show them read-only with "Set
  by the installer". `host_server` and `websocket_url` are shown read-only
  too, with "Change with `change-domain.sh`". The LAN toggle and the ngrok
  tunnel are hidden: nginx is the way in.
- **Product identity.** `GET /api/app-info` (or its equivalent) reports which
  build is running, so the pages and OpenAlgo Mobile can tell. See open
  question 2.
- **Messages that say "desktop window" or "this computer".** Every
  trader-facing sentence that sends the trader to the desktop window gets a
  server wording (sign-in failure ways out, `NO_HOST_MESSAGE`, setup).
  Found with `grep -rn "desktop window\|this computer\|OpenAlgo Desktop"`
  over `src-tauri/src` and `src/`.
- **Updates.** The update notice is already desktop-only. The server shows
  its version in the Profile menu with "Update with `update.sh`".
- **Quit.** The desktop asks before quitting with active runs. The server has
  no quit in the UI; a service stop pauses runs as quitting does, and the
  docs say so.

**Done when.** No page in the server build offers something only the window
can do, and React Doctor and Biome are clean (`react-audit` skill).

### W8. The `.deb` and the systemd unit

- **`.deb`** built with `cargo-deb` on Ubuntu 22.04 (the oldest glibc we
  support) for amd64, and on `ubuntu-24.04-arm` for arm64 with the same
  22.04 glibc baseline checked by `objdump -T`. Contents:
  `/usr/bin/openalgo-server`, `/usr/bin/openalgo-ctl`,
  `/usr/lib/openalgo-server/chromium/` (W4),
  `/lib/systemd/system/openalgo@.service`,
  `/usr/share/openalgo-server/nginx/openalgo.conf.template`.
  `postinst` creates the system user `openalgo` and `/var/lib/openalgo`
  (mode 0700); it never starts an instance by itself. `prerm` stops running
  instances on remove, never on upgrade.
- **systemd template** `openalgo@.service`, one instance per trader:

  ```ini
  [Unit]
  Description=OpenAlgo server (%i)
  After=network-online.target
  Wants=network-online.target

  [Service]
  User=openalgo
  Group=openalgo
  EnvironmentFile=/etc/openalgo/%i.conf     # ports and the trusted proxy only, no secrets
  ExecStart=/usr/bin/openalgo-server serve --data /var/lib/openalgo/%i \
            --http 127.0.0.1:${HTTP_PORT} --ws 127.0.0.1:${WS_PORT} --trusted-proxy 127.0.0.1
  Restart=always
  RestartSec=5
  TimeoutStopSec=60
  LimitNOFILE=65536
  NoNewPrivileges=yes
  ProtectSystem=strict
  ProtectHome=yes
  PrivateTmp=yes
  ReadWritePaths=/var/lib/openalgo/%i
  UMask=0077

  [Install]
  WantedBy=multi-user.target
  ```

  `Restart=always` and `RestartSec=5` follow the web's unit; the hardening
  lines are new (the web's unit has none). The `EnvironmentFile` holds port
  numbers only; the desktop rule of no secrets in the environment stands.

**Done when.** `apt install ./openalgo-server_<v>_amd64.deb` on fresh 22.04
and 24.04 installs with no GUI packages pulled in, `systemctl start
openalgo@main` serves the first-run page, and `apt install` of a newer
`.deb` upgrades in place without touching `/var/lib/openalgo`.

### W9. Native installers that mirror the web's

All scripts share `server/install/lib/common.sh`: timestamped logs in
`/var/log/openalgo-install/`, the web's coloured `log_message`, a
`check_status` helper, `set -euo pipefail`, and Ubuntu detection from
`/etc/os-release` (22.04 or 24.04; any other release stops with a sentence
pointing to Docker).

**`install.sh`** (`sudo ./install.sh`, downloaded from
`raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install.sh`):

1. Asks, as the web does: switch the server to IST (only when it is not),
   the domain (subdomain detection as the web), fail2ban for SSH (y/N).
   Remote MCP is left to the app's own switch (Admin), where the desktop
   already keeps it. Takes `--domain`, `--email`, `--yes` and `--version`
   for unattended runs (used by CI).
2. Swap: a 3 GB swap file below 2 GB of RAM, as the web, without appending
   `vm.swappiness` twice (the web appends it on every run).
3. Packages: nginx, certbot, `python3-certbot-nginx`, ufw, curl, jq. No full
   `apt upgrade` (the web runs one; it is the server owner's call).
4. Downloads `openalgo-server_<version>_<arch>.deb` and `SHA256SUMS` from the
   GitHub release (latest unless `--version`), verifies the checksum and
   installs it. No git clone, no toolchain, no build on the server.
5. Creates instance `main`: `/etc/openalgo/main.conf` with ports 5000 and
   8765, then `openalgo-server config set host_server https://<domain>` and
   `websocket_url wss://<domain>/ws`. An existing instance is never
   overwritten: the script offers to back it up first, as the web does.
6. nginx in two phases, as the web: a temporary port 80 site for the
   challenge, `certbot --nginx` (email `admin@<domain>` unless `--email`),
   then the final site from `openalgo.conf.template`: the web's TLS
   settings, security headers and HSTS, `/ws` and `/ws/` to 8765,
   `/socket.io/` and `/` to 5000 with the web's timeouts and
   `Connection ""`, the webhook access-log guard, plus
   `client_max_body_size` set to the app's own body limit, and
   `limit_req` on `/api/` and `/` at the web Docker installer's 50 r/s and
   10 r/s. `nginx -t` before every reload; a failed test restores the old
   file.
7. `ufw default deny incoming`, allow ssh and `Nginx Full`, enable.
8. Optional fail2ban jail for SSH (the web's settings: 5 failures in 10
   minutes, 1 hour ban, the installer's own address exempt).
9. `systemctl enable --now openalgo@main`, waits for `/api/v1/ping`.
10. Runs `openalgo-server setup` for the trader's account (W6).
11. Prints the URL, the broker redirect URL format
    `https://<domain>/<broker>/callback`, and the `openalgo-ctl` commands.

**`install-multi.sh`**: asks how many instances and a domain for each (as
the web); instance `i` gets service `openalgo@<name>`, data
`/var/lib/openalgo/<name>`, ports `5000+i-1` and `8765+i-1`, its own nginx
site and certificate; runs `setup` for each.

**`update.sh`** (native and Docker):

1. Finds every instance (systemd units or compose projects).
2. Refuses between 09:00 and 23:30 IST without `--force`, as the web's
   `switch-worker.sh`.
3. Copies each data folder's databases to
   `/var/lib/openalgo/<instance>/backup_<timestamp>/` with the service
   stopped (the web copies `db/` the same way).
4. Installs the new `.deb` (checksum verified) or pulls the new image tag.
5. Starts each instance (migrations run at open), waits for `/api/v1/ping`.
6. **Rolls back** an instance that does not come up: reinstall the previous
   `.deb` or image tag, restore its backup, start it, and say so. The web's
   `update.sh` has no rollback.

**`change-domain.sh`**: backs up the nginx site and the instance's settings,
gets a certificate for the new domain (restoring everything if certbot
fails), rewrites the site, sets `host_server` and `websocket_url`, restarts,
and reminds the trader to change the broker's redirect URL. It finds the
site by the instance name it was written with.

**`openalgo-ctl`**: `list`, `status [instance]`, `logs [instance]`,
`restart [instance]`, `backup [instance]`, `setup [instance]`,
`reset [instance]`, for native and Docker installs alike (the web's
`openalgo-status`, `-logs`, `-restart`, `-backup` and `openalgo-ctl` in one).

**Done when.** On fresh Ubuntu 22.04 and 24.04 VMs (amd64 and arm64):
`install.sh` with a real domain gives a working `https://<domain>`; a second
run changes nothing and says so; `update.sh` to a newer build keeps the
account and data; a deliberately broken build is rolled back;
`change-domain.sh` moves to a second domain. `shellcheck` is clean.

### W10. The Docker image and `install-docker.sh`

**`Dockerfile`** at the repository root, three stages on Debian 13 (trixie),
as the web's:

```dockerfile
FROM node:22-trixie-slim AS frontend          # npm ci; npm run build
FROM rust:1.99.1-trixie AS backend            # cargo build --release --locked
                                              #   --no-default-features --features server
FROM debian:trixie-slim AS production         # ca-certificates, tzdata (Asia/Kolkata), curl,
                                              #   chromium (OpenScript live runs, W4)
#   COPY --from=backend   target/release/openalgo-server, openalgo-ctl
#   appuser pinned to UID and GID 1000 (web issue #1394)
#   /data owned by appuser, mode 700
#   EXPOSE 5000 8765
#   HEALTHCHECK curl -fsS http://127.0.0.1:5000/api/v1/ping (answers while locked)
#   USER appuser
#   ENTRYPOINT ["openalgo-server"]
#   CMD ["serve", "--data", "/data", "--http", "0.0.0.0:5000", "--ws", "0.0.0.0:8765"]
```

The frontend is embedded in the binary by `rust-embed`, so the `dist/` the
`frontend` stage builds is copied into the `backend` stage before
`cargo build`. No Python and no shell start script: the binary is
the entry point and the healthcheck is in the image (the web keeps it in
compose).

**`.dockerignore`**: `target/`, `node_modules/`, `dist/`, `.git/`, any data
folder, `*.db`, `*.duckdb`, test fixtures not needed to build.

**`docker-compose.yaml`** (reference, and the template `install-docker.sh`
writes):

```yaml
services:
  openalgo-server:
    image: marketcalls/openalgo-server:${OPENALGO_VERSION:-latest}
    container_name: openalgo-server
    command: ["serve", "--data", "/data", "--http", "0.0.0.0:5000",
              "--ws", "0.0.0.0:8765", "--trusted-proxy", "172.30.0.1"]
    ports:
      - "127.0.0.1:${HTTP_PORT:-5000}:5000"
      - "127.0.0.1:${WS_PORT:-8765}:8765"
    volumes:
      - openalgo_data:/data
    networks: [openalgo]
    restart: unless-stopped
    stop_grace_period: 45s
volumes:
  openalgo_data:
networks:
  openalgo:
    ipam:
      config:
        - subnet: 172.30.0.0/24
          gateway: 172.30.0.1
```

One volume holds the whole data folder (the web needs six because its data
is spread over the tree). Ports are published on `127.0.0.1` only, as the
web's installer does (the web's own reference compose publishes on every
interface). No `.env`: settings are in the database and set with
`docker compose exec openalgo-server openalgo-server config ...`.

**`install-docker.sh`**: the native `install.sh` flow with Docker in place of
the `.deb`: installs Docker from `get.docker.com`, nginx, certbot and ufw on
the host; writes `/opt/openalgo-server/<domain>/docker-compose.yaml` from the
template with the next free port pair (`5000+n`, `8765+n`, kept across
updates as the web's multi-instance installer does) and its own subnet;
pulls the image (no build on the server); same nginx site and certbot flow
with a renewal reload hook; `docker compose up -d`; waits for the
healthcheck; runs `setup` in the container. Several domains on one server
are several runs, each its own folder and compose project.

**Done when.** `install-docker.sh` on a fresh Ubuntu 24.04 amd64 and arm64
server gives a working `https://<domain>`; `docker compose down && up -d`
keeps the account and data; `update.sh` moves to a newer tag and back.

### W11. Publishing the image

- Docker Hub `marketcalls/openalgo-server` (see open question 5 for the
  name), built natively per architecture as the web does.
- Tags: on a release tag `v1.2.3`, the image gets `1.2.3`, `1.2` and
  `latest`; on `master`, `edge` and the short SHA. The web tags only
  `latest` and the SHA; a desktop release is a version, and `update.sh` pins
  one, so version tags are needed.
- The image carries OCI labels (version, revision, source) and a provenance
  attestation and SBOM from Buildx.

### W12. CI and release

New jobs in `.github/workflows/server.yml`, called from `ci.yml` and added
to `ci-ok`'s `needs`, so a pull request cannot merge if the server build
breaks:

| Job | Runner | What it proves |
| --- | --- | --- |
| `server-lint` | ubuntu-22.04, **without** `.github/actions/linux-tauri-deps` | `cargo fmt --check`, `cargo clippy --no-default-features --features server --all-targets --locked -- -D warnings`; the build needs no GTK or WebKit |
| `server-test` | ubuntu-22.04 | `cargo test --no-default-features --features server,test-support --locked`: the HTTP contract tests against the golden fixtures, the WebSocket protocol tests, the runner and W5 and W6 tests, on the server feature set |
| `server-deb` | ubuntu-22.04 (amd64), ubuntu-24.04-arm (arm64) | builds both `.deb`s, checks the glibc baseline, `dpkg-deb --info` shows no GUI dependency, uploads them as artifacts |
| `server-install-smoke` | ubuntu-22.04, ubuntu-24.04, ubuntu-24.04-arm | on a fresh runner: `install.sh --yes --no-tls` with the CI `.deb` (a self-signed certificate in place of certbot), the service starts, `setup` with a piped password, sign-in through nginx, an API key, `/api/v1/ping` and a `/ws` subscription through nginx, `systemctl stop` within 60 s, a second `install.sh` run changes nothing, `update.sh` to the same build and back |
| `server-docker` | ubuntu-latest (amd64), ubuntu-24.04-arm (arm64), no QEMU | Buildx with the GitHub Actions cache per architecture; on a pull request `load: true` and test inside: healthcheck green, `setup`, sign-in, `/api/v1/ping`, a sandbox order through `/api/v1`, `docker stop` within 45 s; on `master` push by digest |
| `server-docker-manifest` | ubuntu-latest | after `server-docker` and `ci-ok`'s other jobs on `master`: merge the two digests with `docker buildx imagetools create`, tag `edge` and the SHA, Trivy (report only, as the web) |
| `server-shellcheck` | ubuntu-latest | `shellcheck` on `server/install/*` |

Also:

- `code_health.py` and React Doctor run for both builds.
- `release.yml`: the same tag builds both `.deb`s (from the CI run it
  verifies, as it already does for the desktop bundles), adds them and their
  checksums to `SHA256SUMS`, and pushes the image tags of W11 after the
  release gate passes. The release notes gain a "Server" section.
- `install-smoke.yml`: the server rows join its matrix with the same
  evidence standard ("installs, starts, signs a trader in").
- `security.yml`: `cargo-deny` and `cargo-audit` for the server feature set
  too; Trivy on the published image weekly; `.trivyignore` shared.
- `ci-runner-retry.yml` already covers runner-capacity failures for the new
  jobs.

### W13. Documentation

- `server/README.md`: the install guide (native, several traders, Docker,
  updates, domain change, backups, `openalgo-ctl`), written for traders as
  the web's `install/README.md` is, and kept true to the scripts (the web's
  README has drifted from its scripts in several places).
- A user guide chapter: "Running OpenAlgo on your own server" (DNS and
  Cloudflare, the broker redirect URL, the SDK base URL, TradingView
  webhooks, signing in after a restart).
- `CLAUDE.md`: a "Server build" section: the two features, what may not use
  Tauri, the trusted-proxy rule, and that a change is not done until both
  builds pass.
- `docs/INDEX.md` ("Install and operate" says today there is no server
  install), `README.md`, `docs/architecture.md` (the runner host),
  `docs/user/troubleshooting.md` (locked after restart, port in use, the browser
  missing, certificate renewal, Cloudflare 521).

## What stays the same for the trader

- **Locked after every restart.** As on desktop, after the service starts
  (a reboot, an upgrade, a crash) the vault is locked until the trader signs
  in. Until then `/api/v1` answers 503, webhooks and bots do not run and
  broker sessions do not resume. A trader who relies on TradingView alerts
  must sign in after a server restart. This differs from the web, whose
  keys sit in `.env` and work at once (see open question 1).
- **One broker logged in at a time**, the 03:00 IST boundary, sandbox mode,
  Semi-Auto and the Action Center, exactly as on desktop.
- **The same API, the same addresses as the web's server install.**
  `https://<domain>` for REST and `wss://<domain>/ws` for the feed, as the
  web's installer sets them. The Python SDK, Amibroker, Excel and MCP
  clients need no other change.
- **Webhooks without ngrok.** TradingView, Chartink, GoCharting and Flow
  webhooks reach the server directly over HTTPS, all day, with the trader's
  computer off.

## Gaps against OpenAlgo web

Compared with the web's server install (`install/`, `Dockerfile`,
`docker-compose.yaml`, `start.sh`) and its fixes up to `e8f98bfda`
(17 December 2026). Each gap is in scope for 1.0.14 unless it says
otherwise.

| Gap | The web | This plan, now |
| --- | --- | --- |
| **Time zone of the server.** A server often runs on UTC. | #2792 moved market timings and the session window to IST midnight after a UTC server showed NSE at 03:45 to 10:00. | The desktop's sessions, calendar and square-off already work in IST. Four places still read the computer's own zone (`chrono::Local`): the alert time (`messaging/alerts.rs` `local_time`), the Telegram chart's date window (`messaging/telegram/bot.rs`), the Groww order reference date (`brokers/groww/orders.rs`) and the system information page (`services/system_info.rs`). They move to IST, with a test that runs them on a UTC clock. The installer's "switch the server to IST" question stays, but correctness must not depend on it. |
| **Sign in after every restart.** | Keys sit in `.env`; webhooks work at once after a reboot. | The vault stays locked until the trader signs in (open question 1). Until that is decided otherwise, the server tells the trader on their alert channels (Telegram, Slack, Discord) when it has started and is waiting for a sign-in, so a reboot at 02:00 is not found at 09:15. |
| **Remote MCP on a server.** | `install.sh` asks whether Remote MCP is on and whether AI clients may place orders. | On a server every MCP client is remote, so the 1.0.13 default (order placement through Remote MCP off) applies to all of them. The installer does not ask; the user guide says where the switch is (Admin, Remote MCP). |
| **Agent engines' command sandbox.** | `install.sh` offers bubblewrap so an agent bot's commands run in a box. | Not needed in 1.0.14: the desktop's Agent runs no engine commands yet. When the engines arrive (1.0.15), the server installers offer bubblewrap as the web's does. |
| **Several instances on one host.** | `install-multi.sh` gives each instance its own cookie names (`session<i>`, `csrf_token<i>`). | The desktop's cookie is host-only (`session`, no `Domain`), so instances on different subdomains never share it. Instances are reached by subdomain only, never by port on one host name; the installers enforce that. |
| **Healthcheck.** | Compose checks `/auth/check-setup`. | The image's `HEALTHCHECK` calls `/api/v1/ping`, which answers while locked (W10). |
| **Other distributions and cloud platforms.** | `install.sh` handles apt, dnf and pacman; `start.sh` configures Railway and Render from the environment. | Out of scope for 1.0.14 (non-goals): Ubuntu 22.04 and 24.04 natively, everything else through Docker. |
| **First account.** | The first visitor of the domain creates it. | Deliberately stricter: `openalgo-server setup` over SSH (W6). |
| **Chromium.** | In the image for Telegram `/chart`. | In the image and the `.deb` for OpenScript live runs (W4); Telegram charts stay native. |

## Security on the open internet

The app binds to loopback natively and to the container's own network in
Docker, with ports published on `127.0.0.1`; nginx is the only way in. On top
of W5 and W6:

- Firewall: only 22, 80 and 443 open (ufw). Ports 5000 and 8765 never
  exposed. Docker's own iptables rules do not open them, because they are
  published on `127.0.0.1` only.
- TLS from Let's Encrypt, renewed by certbot's timer with an nginx reload
  hook; HSTS; the web's TLS settings.
- `limit_req` at nginx in front of the app's own per-endpoint limits.
- The `ubuntu-secure-hosting` skill's baseline: SSH keys only, fail2ban,
  sysctl, unattended security updates. Optional Cloudflare proxy in front
  (WebSockets are supported); then nginx takes the client address from
  `CF-Connecting-IP` only for Cloudflare's published ranges, and the app
  still trusts nginx alone.
- TOTP on the OpenAlgo login is recommended on a server and the guide says
  so.
- Run the `security-audit` skill on W5, W6 and the installers before the
  first release, and record the result in `docs/security/`.

## The trader's install, end to end

Native:

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install.sh
chmod +x install.sh
sudo ./install.sh                 # asks: IST, domain, fail2ban; then your OpenAlgo login
```

Docker:

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install-docker.sh
chmod +x install-docker.sh
sudo ./install-docker.sh
```

Then, either way: in the broker's developer console set the redirect URL to
`https://<domain>/<broker>/callback`, open `https://<domain>`, sign in and
connect the broker.

## Estimate

In Claude Code working hours, for an agent working in this repository on a
Linux machine or WSL (Windows builds of this crate are slow), plus the time
that cannot be compressed.

| Item | Claude hours |
| --- | --- |
| W1 Cargo features | 3 to 5 |
| W2 `openalgo-server` binary and CLI | 1.5 to 2.5 |
| W3 Server keystore | 0.5 to 1 |
| W4 `ChromiumHost` for OpenScript live runs, and the bundled browser | 3 to 5 |
| W5 Trusted proxy (native and Docker), Secure cookie, feed | 2 to 3 |
| W6 `setup` and `reset` from the command line | 1 to 2 |
| W7 Frontend and wording | 1 to 2 |
| W8 `.deb` and systemd unit | 1.5 to 2.5 |
| W9 Native installers (`install`, `install-multi`, `update`, `change-domain`, `openalgo-ctl`) | 4 to 6 |
| W10 Dockerfile, compose, `install-docker.sh` | 2.5 to 4 |
| W11 Image publishing | 0.5 to 1 |
| W12 CI and release | 3 to 5 |
| W13 Documentation | 1.5 to 2.5 |
| Security review pass | 1 to 2 |
| Gaps against the web (above) | 1 to 2 |
| **Total** | **27 to 45** |

After W1 and W2 land, the Rust items (W3 to W7) and the packaging items (W8
to W11) are independent and can run in parallel worktrees (the
`parallel-work` skill), which brings the elapsed time to about 12 to 18
hours.

Not in Claude hours:

- The maintainer's review of W5, W6 and the installers (who can reach a
  trading account over the internet): about 4 to 6 hours.
- Real servers: a fresh Ubuntu VPS on amd64 and one on arm64 with a real
  domain, for the certbot path CI cannot exercise.
- One full trading day on such a server with a real broker, in sandbox and
  then Live, watching descriptors and memory (`perf::endurance`).
- CI time for every job on every platform.

## Phasing

The maintainer's three phases, all in 1.0.14:

| Phase | Items | Result |
| --- | --- | --- |
| 1. It runs without a window | W1, W2, W3, W4 | `openalgo-server serve` works on Ubuntu behind loopback, live OpenScript runs included |
| 2. Safe on the internet | W5, W6, W7, and the time-zone fix in the gaps below | Usable through nginx on a domain |
| 3. Ship it | W8 to W12 | `.deb` and Docker image for x64 and ARM64, installers, proven in CI |
| Throughout | W13 | Each phase ships with its docs |

Within phase 1, W1 and W2 come first; W3 and W4 then run in parallel.

## Open questions for the maintainer

1. **Locked after restart.** Keep the desktop rule (nothing runs until the
   trader signs in), or allow an opt-in unlock for servers (for example a
   key file readable only by the service user), closer to the web where keys
   in `.env` work at once? The plan assumes the rule stays.
2. **Product identity.** OpenAlgo Mobile tells desktop from web by `product`
   in app-info (`docs/mobile.md`). Should the server build report
   `desktop`, `server`, or `web`? It decides which features the phone
   expects.
3. **Release version.** Decided: 1.0.14 (maintainer, 17 December 2026).
4. **Account setup.** Keep setup on the command line only (this plan), or
   allow a one-time setup link printed by the installer, closer to the web's
   first-visitor setup?
5. **Names.** `openalgo-server` for the binary, the package and the image
   (`marketcalls/openalgo-server`), or `openalgo-desktop-server`? The
   Docker Hub repository has to exist before the first push.
6. **Chromium on native Ubuntu.** Bundle a pinned headless Chromium in the
   `.deb` (about 100 MB per architecture, updated with each release, this
   plan), or require the trader to install one (Google Chrome on amd64; on
   arm64 there is no non-snap package on Ubuntu)?
7. **Native distributions.** Ubuntu 22.04 and 24.04 only, or Debian 12 and
   13 as well (the `.deb` would install; it is a matter of testing them)?
8. **The environment-variable rule.** CLAUDE.md says the app reads no
   environment variables but three. The server reads flags only; the
   systemd `EnvironmentFile` is expanded by systemd into flags and never
   read by the app. Confirm that is acceptable.
