# OpenAlgo Desktop on your own Linux server: scope of the server build

The design of the server build that ships from 1.0.14, kept as it was planned
and decided. What it promises today is in
[prd/server-build.md](prd/server-build.md). It describes how this repository
produces, besides the desktop installers, a headless build that a trader
installs on their own Linux server (Ubuntu or Debian), natively or in Docker,
and opens in a browser on their own domain (`https://algo.example.com`).
Written 17 December 2026 against 1.0.13 and revised 18 December 2026 with the
maintainer's decisions of that day.

**Decided (maintainer, 17 December 2026):** the server build is 1.0.14, and
the Agent work planned for 1.0.14 moves to a later release, now 2.0.0 (`docs/roadmap.md`). The
architecture is the maintainer's diagram, "OpenAlgo Desktop as a web app on
Ubuntu: one repo, two builds": one headless instance per trader behind nginx
and Let's Encrypt, the shared `openalgo_desktop_lib` unchanged, a `desktop`
and a `server` Cargo feature, and three phases (it runs without a window;
safe on the internet; ship it). Where this document first proposed something
else, it now follows the diagram:

- **OpenScript live runs open the runner page in headless Chromium** (W4),
  not a Node.js process, so live runs execute the same page as today and
  backtest and live cannot drift. *Replaced on 18 December by an embedded
  JavaScript engine (below).*
- **Three phases**, not five ([Phasing](#phasing)).

**Decided (maintainer, 18 December 2026):**

1. **Linux and Docker, like OpenAlgo web's server install.** The server
   build is a native `.deb` for Linux x64 and ARM64, installed through the
   web-style installers (`install.sh`, `install-multi.sh`, `update.sh`,
   `change-domain.sh`, `openalgo-ctl`) on Ubuntu 22.04 or newer and Debian
   12 or newer (tested on Ubuntu 22.04 and 24.04, Debian 12 and 13), and a multi-architecture Docker image (amd64, arm64). Docker
   also lets a Windows or macOS host run it. On the trader's own computer
   (Windows, macOS or a Linux desktop) the answer stays the desktop app, as
   today, so no Windows or macOS server package is planned.
2. **OpenScript live runs on an embedded JavaScript engine, not headless
   Chromium** (W4). The server runs the same TypeScript engine the desktop
   and the chart use (`openalgo-script` 0.9.0, pinned in `package.json`)
   inside its own process through QuickJS (the `rquickjs` crate), one
   runtime per run. No browser anywhere in the server build.
3. **Locked after restart stays** (open question 1): nothing runs until the
   trader signs in, and the restart-waiting alert stays.
4. **Names** (open question 5): `openalgo-server` for the binary, the
   package and the image; the image is published to the GitHub Container
   Registry as `ghcr.io/marketcalls/openalgo-server` with GitHub's own
   workflow token (W11).
5. **Product identity** (open question 2): the server reports `server`
   (W7, which records what OpenAlgo Mobile does with it).
6. **Docker security practices, and a web app secure enough for the
   internet.** Binding "Done when" items in W5, W6, W7 and W10 to W12,
   gathered with the check that proves each in one checklist
   ([Security on the open internet](#the-checklist)); phase 3 ends with a
   security review.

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

Some traders do not want a desktop app: they want OpenAlgo running on a
Linux server all day and open it in a browser from anywhere, as they do with
OpenAlgo web. The desktop is already a browser pointed at its own server, so
the server version is the same Rust crate built without Tauri, as a headless
binary `openalgo-server`, behind nginx with a Let's Encrypt certificate, one
instance per trader.

One repository, one version number, one release tag, three kinds of
download:

| From the same tag | For |
| --- | --- |
| `.exe`, `.dmg`, `.AppImage`, desktop `.deb` (as today) | Traders on their own computer |
| `openalgo-server_<version>_amd64.deb`, `_arm64.deb` (new) | Native install on an Ubuntu or Debian server, through `install.sh` |
| Docker image `ghcr.io/marketcalls/openalgo-server:<version>` for amd64 and arm64 (new) | Docker on any Linux server, through `install-docker.sh` |

Ubuntu 22.04 or newer and Debian 12 or newer, interim releases included, are
the supported native targets; CI installs on Ubuntu 22.04 LTS and 24.04 LTS
and Debian 12 and 13, and a newer release gets a note, not a refusal. Docker covers other distributions, and Docker Desktop on Windows or
macOS runs the same image, with HTTPS left to the trader there (the installers
are for Linux hosts). Like the web image, the Docker image is built natively
for amd64 and arm64.

## Why this is a build, not a rewrite

What the code already does, checked against 1.0.13:

- **The Rust process owns everything.** `lib.rs`: "The Tauri window is a
  browser pointed at that server." The axum server on `127.0.0.1:5000` serves
  the React app (embedded with `rust-embed`, `server/spa.rs`), `/api/v1`,
  Socket.IO, `/mcp` and the broker callbacks; the feed listens on `:8765`.
- **The frontend talks HTTP and Socket.IO only.** Tauri `invoke` is limited to
  nine shell commands (`commands::handler`: `startup_status`,
  `retry_server`, `restart_server`, `open_external`, `reset_account`,
  `start_fresh`, `window_proof`, `restart_to_update`, `save_card`). `src/lib/desktop.ts`
  already works in a plain browser tab, and the pages that need the shell
  (`ResetAccountCard`, `StartFreshCard`, `UpdateNotice`, voice) already check
  `isDesktopShell()`.
- **Only six Rust files import `tauri`:** `lib.rs`, `commands/mod.rs`,
  `commands/quit.rs`, `commands/save_card.rs`, `updater.rs` and `trading/runner/window.rs`. One more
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
- **No browser on the server.** The web image installs Chromium for
  Telegram `/chart`; the desktop draws those PNGs natively (`font8x8`). With
  OpenScript live runs on an embedded engine (W4), the server build needs no
  browser at all.
- **The runner page asks little of its host.** `src/runner/main.ts`,
  `transport.ts` and `driver.ts` use `fetch` (through a fetcher the
  transport already takes as a parameter), `setTimeout` and `clearTimeout`,
  `Date.now`, `location.hash`, an optional `navigator.locks` and
  `document.title`; the engine adds `Intl.DateTimeFormat` (W4). An
  interpreter in the process can supply those.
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

1. A trader runs one script on a fresh Ubuntu or Debian server, answers the
   same few questions as the web's installer, and uses every screen of
   OpenAlgo Desktop in a browser over HTTPS on their own domain.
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
- A Windows or macOS server package or service. On the trader's own
  computer (Windows, macOS or a Linux desktop) the answer is the desktop
  app, as today; the server build is for Linux servers and Docker, as the
  web's server install is (decided 18 December 2026). Docker Desktop on
  those systems runs the Linux image.
- Railway, Render or other platforms that configure through environment
  variables (the web's `start.sh` cloud mode).
- Unlocking the key vault without the trader's password after a restart
  (decided 18 December 2026: the vault stays locked until the trader signs
  in).
- A Rust OpenScript engine. The shared conformance corpus CLAUDE.md waits
  for now exists (`openscript/cases/`, see W4), so a Rust engine written
  against `spec/compiled-program.md` is possible later; 1.0.14 runs the
  TypeScript engine embedded (W4).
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
   OpenScript live runs: the same TypeScript engine in QuickJS, in process, one runtime
     and one thread per run (EmbeddedHost); no browser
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
src-tauri/src/trading/runner/embedded/   # EmbeddedHost (W4), feature "server"
  mod.rs                            # the host: one QuickJS runtime and thread per run
  globals.rs                        # fetch to the in-process router, timers, the Intl shim
  limits.rs                         # memory limit, interrupt deadlines, the trader's sentences
src-tauri/examples/openscript_conformance.rs   # test-only adapter for the openscript suite (W4, W12)
src/runner/embedded.ts              # the embedded entry: Driver and httpTransport, no DOM
vite.runner.config.ts               # builds dist/runner-embedded.js, one classic script
.github/workflows/server.yml        # server CI jobs, called from ci.yml and gated by ci-ok
```

## Scope in detail

Thirteen work items. Each lists what changes, the files, what "done" means
and the tests.

### W1. Two Cargo features: `desktop` and `server`

**What.** Make everything that needs a window optional, so the server build
links no Tauri, GTK or WebKit and installs on a minimal Ubuntu or Debian
server.

- `Cargo.toml`: a `desktop` feature (in `default`, with `custom-protocol` and
  `runner-window`) that turns on `tauri`, `tauri-plugin-shell`,
  `tauri-plugin-dialog`, `tauri-plugin-updater` and, on Linux, `webkit2gtk`;
  each becomes `optional = true`. A `server` feature for the server-only
  code (W2, W4), which turns on `rquickjs` (optional, so the desktop build
  does not compile QuickJS). `tauri-build` in `build.rs` runs only with
  `desktop`.
- What the server build must not offer is refused, not only hidden: the
  ngrok crate and the OS keychain are not in the server build's dependency
  tree (CI checks `cargo tree`), and the tunnel's and the LAN toggle's
  routes are compiled into both builds but registered or answered only
  when `edition::SERVER` is false (`server::routes::tunnel::table` is
  empty on a server, `/api/tunnel` the JSON 404), so no setting or request
  can start them on a server (nginx is the way in). (Corrected after the
  2026-12-21 audit: an earlier text said the routes were compiled out.)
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
on Ubuntu 22.04 x64 and ARM64 with no `libwebkit2gtk`, `libgtk-3` or
`libayatana` packages installed, and `cargo tree --no-default-features
--features server` shows no `tauri`, `wry`, `webkit2gtk`, `gtk` or `ngrok`.
The default build has the same feature set as today and no `rquickjs`.

**Tests.** CI builds, tests and runs clippy for both feature sets (W12). The
code-health gate passes for both (`#[cfg]` adds no `#[allow]`).

### W2. The `openalgo-server` binary and its command line

**What.** `src-tauri/src/bin/openalgo-server.rs` (`required-features =
["server"]`), grown from `examples/e2e_server.rs` with production options:

```
openalgo-server serve  --data <dir> [--http 127.0.0.1:5000] [--ws 127.0.0.1:8765]
                       [--trusted-proxy <addr> --proxy-secret-file <file>]
openalgo-server setup  --data <dir>     # create the login account (W6)
openalgo-server reset  --data <dir>     # start fresh after a forgotten password (W6)
openalgo-server config --data <dir> set host_server https://algo.example.com
openalgo-server config --data <dir> set websocket_url wss://algo.example.com/ws
openalgo-server status --data <dir>     # version, ports, locked or unlocked, broker connected
openalgo-server status --health [--http 127.0.0.1:5000]   # the container healthcheck (W10)
openalgo-server mcp    ...              # the existing stdio MCP server, unchanged
```

- `serve` beyond loopback (`--http 0.0.0.0:5000`, Docker) refuses to start
  without both `--trusted-proxy` and `--proxy-secret-file` (W5): a server
  reachable without its proxy would name no visitor. The image's default
  command and `docker-compose.yaml` pass both.
- `mcp` (stdio) forwards to the running server's `POST /mcp` over
  loopback. On a server, a loopback caller that is not the proxy is not
  this computer (W5), so the bridge is refused unless the trader has
  turned Remote MCP on (Admin), with its token, as any remote client.

- `status --health` opens no data folder: it asks the running server's
  `/api/v1/ping` on loopback and exits 0 on a reply, the locked 503 envelope
  included (a locked server is healthy, it waits for the trader), and 1
  otherwise. It is the image's `HEALTHCHECK`, so the image needs no `curl`
  and no shell.

- `serve` opens `AppState::open_upgrading` with `OpenOptions` for the server
  (system clock, every broker, the keystore of W3), takes the
  `DataFolderLock`, then starts what the desktop's `start_services` starts:
  session expiry, monitor, health, wake, the HTTP server, strategy,
  OpenScript schedules, Chartink, the Agent catalogue refresh, the feed.
  Sets the runner host to `EmbeddedHost` (W4).
- Stops cleanly on SIGTERM and SIGINT through `AppState::shutdown` (owned
  tasks aborted, runs paused, listeners closed), as the desktop does at quit,
  within 45 seconds (the web's `stop_grace_period`).
- Logs to standard output with `log_filter(false)`; journald or
  `docker logs` stores them. No ANSI colours when not a terminal.
- `config` writes the server settings that the installers need into
  `openalgo.db` while the server is stopped (the data-folder lock enforces
  it; a lock file that cannot be opened refuses too, and `config` and
  `status` run only as the data folder's owner, as `setup` does, so root
  leaves no file the service cannot open). It takes no secret: no broker key, password or API key is ever a
  command-line argument.
- No `.env` file, as on desktop. The installers write flags into the
  systemd unit's per-instance file or the compose `command:`, and settings
  through `config`.
- A port already in use is reported on standard error with the fix, and the
  process exits non-zero so systemd and Docker show it.

**Done when.** `openalgo-server serve --data <empty dir>` on Linux serves the
first-run page at `http://127.0.0.1:5000`, `/api/v1/ping` answers the web's
503 locked envelope, `status --health` exits 0 against it, and SIGTERM ends
it within 45 seconds with no "task still running" in the log.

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

### W4. OpenScript live runs without a window: `EmbeddedHost`

**What.** Today each live run is a hidden Tauri window loading
`/openscript-runner.html#run=<id>&token=<secret>`, and the page runs the
`openalgo-script` engine the chart and the backtest run. The server build
runs that same engine, the same version from the same lockfile
(`openalgo-script` 0.9.0), inside its own process with QuickJS through the
`rquickjs` crate (maintainer, 18 December 2026). No browser, no second
process, no new engine: backtest and live still run one engine, so they
cannot drift.

- **The bundle.** A small entry, `src/runner/embedded.ts`, builds the same
  `Driver` and `httpTransport` that `main.ts` builds, but takes the run id
  and token as arguments from Rust instead of reading `location.hash`, and
  touches no DOM. Vite builds it with the driver and the engine into one
  classic script (`dist/runner-embedded.js`, the dynamic
  `import('openalgo-script')` inlined), which `rust-embed` already
  embeds with `dist/`. The page entry `main.ts` stays for the desktop
  window. A Vitest test pins that both entries use the one `Driver` and
  `httpTransport` (no copy). Precompiling the bundle to QuickJS bytecode at
  build, so a start does not parse it, is an option W4 measures.
- **The globals the host supplies.** What the page uses, read from
  `src/runner/main.ts`, `transport.ts` and `driver.ts`, and what the engine
  uses, read from its `dist/core`:

  | Used by | API | In QuickJS | Host |
  | --- | --- | --- | --- |
  | `transport.ts` | `fetch` (through the `fetcher` parameter `httpTransport` already takes), `response.status`, `.ok`, `.json()` | No | A Rust function: the request goes to the app's router in process (below) |
  | `driver.ts`, `main.ts` | `setTimeout`, `clearTimeout` | No | Timers on the run's own event loop |
  | `driver.ts` | `Date.now`, `Promise`, classes, getters | Yes | Nothing |
  | `main.ts` | `location.hash`, `URLSearchParams` (in `readFragment`) | No | Not needed: `embedded.ts` takes the run and token as arguments |
  | `main.ts` | `navigator.locks` (keeps a hidden page from being suspended) | No | Not needed: a thread is never suspended |
  | `main.ts` | `document.title` | No | Not needed |
  | the engine, `stdlib/calendar/zone.js` | `Intl.DateTimeFormat(..., {timeZone}).formatToParts` | **No** | A minimal shim backed by `chrono-tz` (below) |
  | the engine | `BigInt`, `\p{L}` regular expressions, `Array.prototype.at`, `Object.hasOwn`, `replaceAll` | Yes (QuickJS-NG) | Nothing |

  The "In QuickJS" column is for QuickJS-NG, which current `rquickjs`
  releases bundle; W4 pins the crate version and a test runs each row's
  API in the embedded runtime.

  **`Intl` is the one the page never named, and every run needs it.** The
  instrument facts the runner hands the engine carry
  `timezone: "Asia/Kolkata"` (`trading/instrument.rs`), and the engine's
  session, timeframe and calendar code reaches `zone.js` for it. Without
  `Intl` the engine catches the failure and treats the zone as unknown (its
  OS6005 path), which the chart never does. The shim implements
  `new Intl.DateTimeFormat('en-US', {timeZone, hourCycle: 'h23', era,
  year, month, day, hour, minute, second})` and `formatToParts`, answering
  the era, year, month, day, hour, minute and second parts from `chrono-tz`
  (already a dependency), and throws for a zone `chrono-tz` does not hold,
  as a browser throws `RangeError`. Its tests compare its parts with
  Node's for every zone the engine accepts, across daylight-saving changes
  and before the common era. `chrono-tz` and the browser's ICU carry their
  own copies of the time-zone database; for `Asia/Kolkata` (no change
  since 1945) they agree on every bar a broker serves.
- **`fetch` goes to the router in process.** The host's `fetch` builds an
  `http::Request` and calls the app's own router with
  `tower::ServiceExt::oneshot`, as `mcp/dispatch.rs` already does, marked
  as the runner's own in-process call (an extension, as
  `source::ThroughBuiltInTunnel` marks the tunnel). No socket, no port, and
  the run token never appears in a command line, a URL a log could record
  or a network packet. In the server build the
  `/openscript/runner/host/` routes then answer only that in-process call,
  so they are not reachable through nginx at all; the token stays, as
  defence in depth and to name the run. The page routes, their answers and
  the Rust runner are unchanged.
- **One runtime and one thread per run.** `EmbeddedHost` implements
  `RunnerHost`: `open` starts an owned thread (`openscript-<run>`, its
  `JoinHandle` kept) that creates one `rquickjs` runtime with one context,
  installs the globals, evaluates the bundle and starts the run; `close`
  asks the run to stop (the interrupt handler below sees it), wakes its
  loop and joins the thread with a bound; `open_count` counts live
  threads. Why a runtime per run rather than one runtime with a context per
  run: QuickJS sets the memory limit, the garbage collector and the
  interrupt handler per runtime, not per context, and one runtime runs on
  one thread. Contexts in one runtime share one heap and one thread, so one
  run's runaway loop would stall every other run, and a run stopped for
  memory would take the others with it. A runtime per run costs its own
  heap and its own copy of the parsed bundle, a few megabytes each (W4
  measures it); a trader runs a handful of strategies, so isolation wins.
  Why a thread and not the async runtime: an interpreter executing a bar is
  CPU work, and on Tokio's workers it would hold the threads that serve
  HTTP and judge ticks (CLAUDE.md, "CPU-heavy work on the blocking pool can
  starve the runtime"). Each thread drives its run's promise jobs and timers
  with a current-thread event loop of its own.
- **Warm-up and per-bar cost.** QuickJS is an interpreter with no JIT, so
  the same script runs many times slower than in the browser. A run
  replays `history_days` of bars first (5 days by default, about 1,900
  one-minute bars on NSE), then executes one bar at a time as the runner's
  10-second bar poll delivers them. W4 measures, on the CI ARM64 runner and
  on a one-vCPU server: loading the program, the warm-up over the default
  history, and the worst single bar, for the sample strategies and the
  heaviest conformance cases. Targets: warm-up under 10 seconds, a bar well
  under 1 second. A script slower than that is told in its run log, never
  left to fall silently behind.
- **Limits per run.** Each runtime gets a memory limit
  (`set_memory_limit`, 256 MB to start, set from W4's measurements) and a
  stack limit, and an interrupt handler that stops the run when the trader
  stops it or when the script runs past its deadline (one bar: 5 seconds,
  half the bar poll, each bar timed by itself when several arrive together;
  the history replay as a whole: 120 seconds). The engine's own language limits (a million array elements and the rest of
  its `DEFAULT_LIMITS`) are unchanged, so the host's limits are backstops
  sized above any script that runs on the chart, never a second, stricter
  language. A run stopped by either ends the way a page that stopped ends
  today (`/ended` with the sentence), as does one whose session settled
  without the run having been closed, with a trader's sentence, for
  example: "Supertrend breakout was stopped because it needed more memory
  than one strategy may use on this server. Nothing further was sent for
  it. Shorten its history or simplify the script, then start it again." and
  "Supertrend breakout was stopped because one bar took longer than 5
  seconds to run. Nothing further was sent for it."
- **Determinism.** The same compiled program, the same engine version and
  the same bars give the same numbers, because both runtimes use IEEE
  doubles and the engine leaves nothing to the runtime's maths library: it
  computes its transcendental functions itself in exact `BigInt`
  arithmetic (`stdlib/maths/`), the `Math` functions it calls are exact
  (`abs`, `floor`, `ceil`, `trunc`, `sign`, `min`, `max`, `sqrt`, `round`),
  and `Math.pow` and `Math.log10` appear only in the suggested budget of an
  error message. Dates are decomposed with UTC getters, never local time.
  This is proven, not argued: the openscript conformance suite runs through
  the embedded host in CI (W12), through a test-only adapter
  (`examples/openscript_conformance.rs`) that speaks the adapter command
  line of `spec/conformance.md` section 9. The cases are not in the npm
  package; CI checks out `marketcalls/openscript` at the commit of the
  pinned version's tag. The repository holds 127 cases (72 `core`, 47
  `chart`, 8 `strategy`; 106 at the September numerical audit), and the
  embedded host must pass every case the desktop's own run of the engine
  passes. A second test replays the sample strategies over recorded bars
  in the embedded host and in Node and compares every routed intent and
  plotted value.
- `NO_HOST_MESSAGE` (`trading/runner/mod.rs`) says "Start OpenAlgo Desktop
  normally", which is wrong on a server: the server build gets its own
  sentence for when the engine cannot start.

No order logic moves. The Rust runner keeps doing everything it does today:
bars every 10 seconds, order mapping, `force_live`, Action Center following,
unconfirmed orders, per-run books, Pause and Stop, schedules, logs
(`docs/openscript.md`). On the web the same job is done by a Python process
(`openscript_host`); here it was already Rust.

**Later, not 1.0.14.** A Rust engine implementing the compiled-program
format (`openscript/spec/compiled-program.md`, the strategy runtime of
`spec/stdlib.md` section 17, `docs/integrating/your-own-engine.md`) and
proven by the same conformance cases, as the web's Python engine is, would
remove the interpreter. It is a separate project.

**Done when.** A sandbox run of a sample strategy started from `/charts` on
the server places the same orders, at the same bars, as the same run in the
desktop app, and a backtest of that script in the browser agrees with both.
The conformance suite passes through the embedded host. `lsof -p <server
pid>`, the thread count and the resident set are flat after 100 start and
stop cycles (the `fd-audit` skill), and every run's thread is gone once the
run stops. A script with an endless loop and one that allocates without end
are each stopped with their sentence while a second run carries on.

**Tests.** The runner's Vitest suites run unchanged. Rust tests start and
close `EmbeddedHost` runs against the real bundle (all platforms CI builds
the server feature on), the `Intl` shim against Node's answers, the two
limits, and the conformance suite (W12).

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
  exactly that address **and the request carries the proxy's secret**
  (below), take the client address from `X-Real-IP`, which
  the nginx site **sets** to `$remote_addr` (and nginx overwrites
  `X-Forwarded-For` with `$remote_addr` too, rather than appending to what
  the client sent), so there is one value and nothing the client wrote
  survives. Behind Cloudflare, when the trader turned it on, nginx's
  `real_ip` module sets `$remote_addr` from `CF-Connecting-IP` for
  Cloudflare's published ranges only (W9, `openalgo-ctl cloudflare`). Any other
  peer: headers ignored, as today. Never on in the desktop build.
- **The proxy proves itself (2026-12-21 audit, M2).** The address alone
  proves nothing on a server: any process on the host can connect from
  `127.0.0.1` (or, for Docker, through the published port, from the
  gateway) and write `X-Real-IP` and `X-Forwarded-Proto`. Each instance has
  a secret, 64 random hex digits the installers write to
  `/etc/openalgo/proxy/<instance>.secret` (root, 0600, in a 0700 folder).
  nginx sends it in `X-OpenAlgo-Proxy-Secret` from a root-only include,
  `/etc/openalgo/proxy/<instance>.nginx`, after the proxy snippet in every
  location, with `proxy_set_header`, so any copy the client sent is
  replaced. The app reads it from `--proxy-secret-file`: natively the
  systemd credential (`LoadCredential=proxy-secret:...`, `${CREDENTIALS_DIRECTORY}/proxy-secret`,
  never the environment or the command line), in Docker the compose
  secret `proxy_secret` (`/opt/openalgo-server/<instance>/proxy-secret`,
  owned 1000:1000, 0400). It keeps only the secret's SHA-256 and compares
  in constant time (`server::source::ProxySecret`); the header must appear
  exactly once. Only a request from the trusted address that carries the
  secret is `Proxied`, and only such a request's `X-Forwarded-Proto` counts
  (`proxied_https`); any other request from that address is `Tunnel`.
- **Behind a proxy, loopback is not this computer (M1).** Once a trusted
  proxy is configured (always, in `serve`), every loopback peer that is not
  the proven proxy (`127.0.0.2`, `::1`, the proxy without its secret) is
  `Source::Tunnel`, never `Local`: on a server, a local process is not the
  trader. Only an in-process call (no peer) is `Local`. The desktop, which
  never has a trusted proxy, keeps loopback as this computer.
- **Instances do not see each other.** All native instances run as the
  user `openalgo`; the unit hides the others: `TemporaryFileSystem=` over
  `/var/lib/openalgo` with `BindPaths=` of the instance's own folder, and
  systemd shows a namespaced unit only its own `/run/credentials`
  directory. `server/ci/smoke-native.sh` checks both from inside the
  unit's mount namespace.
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
- **A proxied caller is never this computer, whatever address it
  carries.** `mcp/http.rs` decides "local" from the address alone
  (`is_local(ip)`, through `ClientIp`): loopback reaches `/mcp` with Remote
  MCP off and may place orders with the remote order switch off. Today a
  proxied caller's address is `PROXIED_CALLER`, never loopback, but a
  `Proxied(addr)` carries the visitor's own address, and a request through
  nginx from the server itself carries `127.0.0.1`. Every check that means
  "this computer" reads the `Source` (`Source::Local` only), never
  `ip().is_loopback()`; W5 moves `mcp/http.rs` and any other such check
  (found with `grep -rn "is_loopback\|is_local"` over `src-tauri/src`) to
  it.
- The five availability guarantees (CLAUDE.md, "Limits and bans keep five
  availability guarantees") are checked again for `Source::Proxied`, with
  its rows in `availability_guarantees_hold_on_every_surface`.

**Hardening for the internet.** What the app already does, and what the
server build adds or changes:

| Control | Today (cited) | Server build |
| --- | --- | --- |
| Framing | `X-Frame-Options: DENY` on every response (`server/mod.rs`) and `frame-ancestors 'none'` in the CSP (`server/csp.rs`) | Kept |
| MIME sniffing, referrer | `X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin` on every response (`server/mod.rs`) | Kept |
| `Permissions-Policy` | Not set | Set on every response: `camera=(), microphone=(self), geolocation=(), payment=(), usb=(), screen-wake-lock=(), web-share=()` (voice uses the microphone on the trader's own page) |
| HSTS | Not set by the app | nginx sets it (W9), and the app sets it too on a response for the `https` `host_server` host, so a missing proxy header is not a gap |
| CSP `connect-src` | `'self'`, loopback wildcards and the feed origin (`server/csp.rs`) | `'self'` and the `wss://<domain>` feed origin only: on a visitor's browser, loopback is the visitor's own computer |
| Session cookie | `HttpOnly; SameSite=Lax; Path=/` (`server/middleware.rs`), `Secure` only through the HTTPS tunnel (`served_over_https`, `mark_cookies_secure`) | `Secure` for the `https` `host_server` host (above). `SameSite` stays `Lax`: `Strict` would break broker sign-in, because `oauth_callback` (`server/routes/broker.rs`) reads the browser session on the broker's redirect, a cross-site navigation on which a `Strict` cookie is not sent |
| Host allowlist | `host_allowed` (`server/middleware.rs`): the `host_server` host, loopback names on the app's port, and any IP literal when the bind is not loopback (the LAN case) | The `host_server` host and loopback only. Docker binds `0.0.0.0`, which today admits any IP literal as `Host`; the server build never does. nginx adds a `default_server` that closes connections for any other name (W9) |
| Feed `Origin` | `origin_allowed` (`feed/server/mod.rs`) admits the public host's origin, loopback and no `Origin` (a program such as the SDK) | Unchanged; proven through nginx: a `wss://<domain>/ws` upgrade with a foreign `Origin` is refused |
| Remote MCP | Off by default; order placement through it off until the trader turns it on (`mcp/store.rs`, migration 106, 1.0.13) | Unchanged, and on a server every MCP caller is remote (the `Source` rule above) |
| Tunnel and LAN toggle | Desktop features | Compiled in, refused at runtime: no route, no setting (W1) |
| Answers nginx makes itself (413, 429, 502, 504) | n/a | A closed `Content-Security-Policy` (`default-src 'none'`) and `Cross-Origin-Opener-Policy: same-origin`, sent only when the app's answer has none (`conf.d/openalgo.conf` maps), so an app answer still carries one copy |
| Webhook credentials | n/a | The Chartink `webhook_id` and the strategy `webhook_token` answers (create, read, list, rotate) are `Cache-Control: no-store` |

**Done when.** Through nginx, natively and in Docker, two browsers on
different addresses have separate sign-in budgets and rate limits; a forged
`X-Forwarded-For` or `X-Real-IP` sent from any peer but the trusted one is
ignored; the session cookie carries `Secure`, `HttpOnly` and `SameSite=Lax`
on `https://<domain>`; every response carries HSTS, `nosniff`,
`Referrer-Policy`, `X-Frame-Options`, the CSP with `frame-ancestors 'none'`
and `Permissions-Policy`, from the app as well as from nginx; a request
naming any other `Host` (the server's IP address included) is refused; a
request through nginx from the server itself is not treated as this
computer by `/mcp` or any other check; a feed upgrade with a foreign
`Origin` is refused.

**Tests.** Unit tests in `source.rs` for every combination (trusted peer,
untrusted peer, missing header, several entries, IPv6, the Docker gateway,
a proxied loopback address). An HTTP test that a forged header from a
non-trusted peer changes nothing. The availability-guarantees rows for
`Proxied`. `host_allowed` and header tests for the server feature set. The
`security-audit` skill on the change.

### W6. The account: the web's setup form (a one-time setup link opt-in), password reset from the command line, two-factor sign-in optional

**What.** `POST /setup` refuses every caller but this computer ("Create your
account on the computer where OpenAlgo Desktop is installed",
`server/routes/auth.rs`), and Start fresh and key migration need the desktop
window's proof (`security/window.rs`). On the server every visitor comes
through nginx. The trader sets up the account once the site is live, in
the browser (maintainer, 2026-12-21), and the way to do it is the web's
(maintainer, 2026-12-22: "cant we have the setup like openalgo web. the
user will fill up the form for the first time?"): while no account exists,
whoever opens the site first fills in the setup form. A one-time setup link
that a stranger who finds a fresh site cannot get round stays available as
an opt-in per instance.

- **The rule** (`security::account_rules`, `setup_from_any_browser`):
  `serve` lets a browser at any address post the setup form while no
  account exists; the desktop keeps "this computer only". Once the account
  exists the form is closed for good: `AuthService::setup` checks for an
  account and creates it in one transaction under the vault lock, so two
  first visitors create one account and the other is told "An account
  already exists" and sent to sign in.
- **The mode is per instance: the link's record** (`services::setup_link::
  required`). An instance asks for its setup link while its data folder
  holds `setup-link`; a record that cannot be read, or whose presence
  cannot be told, asks for it too (fail closed). `openalgo-server
  setup-link` writes it, so the installers' `--setup-link` (or yes to the
  installer's question, default no) and `sudo openalgo-ctl setup-link`
  after the install both switch the instance to the link; creating the
  account deletes it. Deleting the file by hand before the account exists
  switches the form back on. `GET /auth/check-setup` answers
  `needs_setup_link` on the server (never while an account exists); the
  desktop's answer is the web's, unchanged.
- **The setup link** (`services::setup_link`). `openalgo-server setup-link
  --data <dir> --site https://<domain>` draws 32 random bytes and prints
  `https://<domain>/setup#<token>` (base64url). An installer run with
  `--setup-link` makes it before the instance's first start (for Docker,
  from a one-off container on the instance's volume), so the site never
  shows the open form, and prints it at the end, on the terminal only (the
  install log records that a link was made and printed, not the link). A
  run whose instance was already set up (an install interrupted after
  writing its files) makes the link the same way before it starts the
  instance. A link that cannot be made, then or at the end, stops the
  install with the instance offline, so `--setup-link` never leaves the
  open form serving. Offline (`take_offline`) means a native unit
  stopped and disabled (a reboot does not start it) or a Docker
  instance's container removed (its volume kept), plus a marker,
  `/etc/openalgo/offline/<instance>`, while which `start_instance`,
  `start_and_wait`, `openalgo-ctl restart` and `update.sh` refuse to
  start it. The marker is written before each scripted account or setup
  link is attempted, so a run that dies half-way leaves it offline, and a
  marker that cannot be written stops the install before anything starts,
  leaving a second block that every start honours (`kept_offline`): a
  native unit masked, or a Docker instance's own marker
  (`/opt/openalgo-server/<instance>/.offline`). Only a later run whose
  scripted account or setup link succeeds, or that finds the account
  already there, lifts the marker and either block (`back_online`) (deleting it by hand serves the open form instead).
  "The account already exists" is read from `openalgo-server
  setup-link`'s exit code 3, never from its text, which a container
  runtime's messages share.
  `update.sh` stops, backs up and starts only the instances running when
  it began, and leaves a stopped Docker instance un-updated. An instance
  that could not be stopped is reported loudly
  (`server/ci/test-account-step.sh`, every case under `set -e` with the
  server commands, the setup check, systemd and Docker stubbed).
  An installer run again on an instance that asks for its link and has no
  account prints a new one. `sudo openalgo-ctl setup-link [instance]`
  prints a new one, replacing the last, and works while the server runs
  (it takes no folder lock; the server reads the link at every check).
  Only the token's SHA-256 and when it was issued are kept, in
  `setup-link` in the data folder (owner only, written atomically),
  compared in constant time. It works until the account exists, for 7 days
  at most (an expired record still asks for a link: a new one is the way
  on); creating the account (in the browser or on the terminal) deletes
  it, and `setup-link` refuses once an account exists. The file is not in
  `db::upgrade::STORES`: an update's backup has no use for it.
- **The token never reaches a log.** It travels in the URL fragment, which
  browsers never send, so nginx, the app and a Referer never see it. The
  setup page reads `location.hash` once, clears it with
  `history.replaceState`, and sends the token in the form's body
  (`setup_token`, `components/auth/SetupLink.tsx`). Opened without a
  token, the server's page asks `/auth/check-setup` first: the plain form
  when the instance asks for no link, otherwise "Open your setup link
  (sudo openalgo-ctl setup-link)" instead of the form.
- **`POST /setup` on the server** (`server/routes/setup_link.rs`): refused
  from another site before anything counts (and the CSRF token checked),
  under the sign-in page's per-address limits. Where the instance asks for
  its link, a missing, wrong or expired token spends the source's sign-in
  failure budget as a wrong password does, and a right one creates the
  account and deletes the link. A form posted once the account exists
  spends the budget too (someone trying to claim a server that has its
  account); a field the rules refuse does not. The page sends the trader to
  sign in.
- **The installers' default** ends with "Open https://<domain>/setup now and
  create your OpenAlgo account. Until you do, anyone who opens the site
  can create it." and how to require a link instead. The trade-off is in
  `docs/security/known-residuals.md`.
- **On the terminal** (the fallback, and scripted installs).
  `openalgo-server setup --data <dir>` asks for user name, email and
  password (no echo), then "Turn on two-factor sign-in with an
  authenticator app now? [y/N]"; yes enrolls an authenticator there (a QR
  code drawn in the terminal and the key as text; nothing is written until
  a code from it is right, `AuthService::setup_with_authenticator`). On an
  account without two-factor sign-in it offers it the same way (default
  no). `setup --user <name> --email <address> --password-stdin` reads the
  password once from standard input and asks nothing (two-factor off); an
  account already there is left as it is and the command succeeds, so an
  installer run twice changes nothing. A password is never an argument or
  an environment variable. `sudo openalgo-ctl setup` stops the instance and
  runs it.
- **Scripted installs.** `install.sh`, `install-multi.sh` and
  `install-docker.sh` take `--admin-user`, `--admin-email` and the password
  from `--admin-password-file` (a regular file owned by root, not readable
  by group or others, else refused) or `--admin-password-stdin`, read once
  and checked against the password rules before anything is installed. The
  account is created with `setup --password-stdin` (the password piped
  from the shell's `printf` builtin, so it is in no process list) before
  the instance's first start, so the site never shows the setup form; a
  run whose instance was already set up creates it before anything starts
  the instance (a running one is left alone only when its setup check
  says `"needs_setup": false`; any other answer stops it first, and an
  account already there counts as done). An account that
  cannot be created stops the install with the instance offline: a
  scripted install never falls back to the open form. The password never goes
  to the install log, which is scrubbed of it at the end as a precaution.
- `openalgo-server reset --data <dir>` does what Start fresh does
  (`commands::start_fresh`): new keys; account, settings and history kept;
  broker keys, API key and two-factor sign-in set up again (asked, default
  no). It asks for a typed confirmation and the new password. The server
  must be stopped, which the `DataFolderLock` enforces. Start fresh has no
  route on the server.
- **Two-factor sign-in is optional, off by default** (maintainer,
  2026-12-21: "i dont want totp to be enabled by default", "let the user
  enable it if he wants"), and recommended for a server on the internet.
  While it is off the password alone signs in; once it is on every sign-in
  asks for the code before anything opens. Profile's TOTP tab turns it on
  and off differently from the desktop's, because a server session is more
  exposed than a desktop window (`services::two_factor_service`,
  `server/routes/two_factor.rs`, `components/auth/ServerTwoFactor.tsx`):
  - `POST /auth/2fa/enroll` (the current password, proven again in that
    request) answers a new secret and its QR code with `Cache-Control:
    no-store`; every start draws a new one, kept only in that browser
    session for 10 minutes, so an abandoned one is never used. It is
    refused while an authenticator is stored (`totp_enabled`, whatever
    sign-in asks of it), so a stolen session cannot swap the authenticator
    with the password alone: replacing one means turning it off first,
    which needs a code from it.
  - `POST /auth/2fa/enroll/confirm` (a code from that secret) stores it,
    encrypted, and turns it on for every sign-in; the code's time step is
    spent, as at a sign-in. The write looks at the account again inside
    its transaction and refuses when an authenticator was set up
    meanwhile (another session, the terminal), and turning two-factor
    sign-in on or off forgets every session's waiting enrollment
    (security review 2026-12-21).
  - `POST /auth/2fa/off` needs the password and a current code.
  - The seed stored for the account never leaves the server:
    `/auth/profile-data` returns none, and `/auth/2fa/configure` (the web's
    switch, which needs a code only) is refused.
  - Each is one check of the password or a code from a signed-in session:
    refused from another site first, then counted against the session's
    own budget (5 wrong answers an hour, then it is signed out and told
    so) and the per-address and source sign-in budgets.
  - A lost phone: `sudo openalgo-ctl two-factor off [instance]` (behind
    `openalgo-server two-factor off --data <dir>`, root only through the
    data folder's owner) asks for the account's password on the terminal
    and turns it off; `two-factor on` enrolls a new authenticator there.
- All the commands run as the service's user, so the files keep their
  owner and mode (`security/fsperm.rs`).

**Done when.** A fresh server cannot be claimed from the browser without
its link; the link creates the account once, then is gone, and a wrong,
missing, expired or reused token is refused and counted; the password alone
signs in while two-factor sign-in is off; Profile shows a new key only after
the password, turns it on only after a code, and a sign-in then asks for the
code before anything opens; turning it off needs the password and a code;
`reset` followed by sign-in with the new password works and the old broker
keys are gone. Start fresh is refused from every browser on the server
build (command line only).

### W7. Frontend and wording for the server build

Small, because the pages already check `isDesktopShell()`.

- **Server Settings (`/settings/server`).** In the server build the bind
  host and ports come from the command line: show them read-only with "Set
  by the installer". `host_server` and `websocket_url` are shown read-only
  too, with "Change with `change-domain.sh`". The LAN toggle and the ngrok
  tunnel are absent (W1): nginx is the way in.
- **Product identity** (as built in 1.0.14, lane114/proxy): `"product":
  "desktop"` with `"edition": "server"`, the fallback below, until an
  OpenAlgo Mobile release reads `server`. The maintainer's decision of
  18 December 2026 was `server`:
  `GET /auth/app-info` and the device discovery document answer
  `"product": "server"` (they answer `"desktop"` today,
  `server/routes/auth.rs`), so the pages and OpenAlgo Mobile can tell the
  builds apart. What OpenAlgo Mobile 0.2.x does with it, from
  `docs/mobile.md` ("How the app tells Desktop from web"): `"desktop"` is
  the only value it reads as Desktop, and any other string means OpenAlgo
  web. Sign-in is the same device flow on both, so the phone still signs
  in. But the app switches features on by server version, from a Desktop
  table (floor `1.0.11`) or a web table (floors `2.0.x`), and read as web
  a `1.0.14` is below every web floor: the order stream on the WebSocket,
  the 15-second authentication deadline, option-chain Greeks, GTT, the
  JSON 404 and the rest of that table would most likely be treated as
  missing. So `server` needs an OpenAlgo Mobile release that reads it as
  it reads `desktop`, before or with 1.0.14. If that release cannot come
  first, the fallback is `"product": "desktop"` with a separate
  `"edition": "server"`, which today's app ignores. Mobile's own code is
  not in reach of this repository; `docs/mobile.md` is the source.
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

- **`.deb`** built with `cargo-deb` on Ubuntu 22.04 (glibc 2.35, the
  oldest we support; Debian 12 has 2.36 and Debian 13 2.41) for amd64, and
  on `ubuntu-22.04-arm` for arm64, the runner the desktop's ARM64 tests
  already use, with the 22.04 glibc baseline checked by `objdump -T`. The
  same package serves Ubuntu 22.04 or newer and Debian 12 or newer (glibc
  is forward compatible); its dependencies are only what all of them ship (`libc6`, `libgcc-s1`,
  `libstdc++6` for DuckDB, `ca-certificates`). Contents:
  `/usr/bin/openalgo-server` (the OpenScript engine is inside it, W4),
  `/usr/bin/openalgo-ctl`,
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
  Type=exec                                 # a start fails if the binary cannot run
  User=openalgo
  Group=openalgo
  EnvironmentFile=/etc/openalgo/%i.conf     # ports only, no secrets
  LoadCredential=proxy-secret:/etc/openalgo/proxy/%i.secret
  ExecStart=/usr/bin/openalgo-server serve --data /var/lib/openalgo/%i \
            --http 127.0.0.1:${HTTP_PORT} --ws 127.0.0.1:${WS_PORT} --trusted-proxy 127.0.0.1 \
            --proxy-secret-file ${CREDENTIALS_DIRECTORY}/proxy-secret
  Restart=on-failure
  RestartSec=5
  TimeoutStopSec=50
  LimitNOFILE=65536
  MemoryMax=3G                              # five OpenScript runs and two short jobs of 256 MiB, and the app
  StateDirectory=openalgo/%i
  TemporaryFileSystem=/var/lib/openalgo:ro  # the other instances' folders hidden
  BindPaths=/var/lib/openalgo/%i
  NoNewPrivileges=yes
  ProtectSystem=strict
  ProtectHome=yes
  PrivateTmp=yes
  SystemCallFilter=@system-service
  SystemCallFilter=~@privileged @resources
  UMask=0077
  # ... and the rest of server/systemd/openalgo@.service (no AF_NETLINK:
  # the server build never reads its own interface list)

  [Install]
  WantedBy=multi-user.target
  ```

  `Restart=on-failure` and `RestartSec=5`: a crash or a failed start is
  retried, a stop by the operator is not (the web's unit has
  `Restart=always`); the hardening
  lines are new (the web's unit has none). The `EnvironmentFile` holds port
  numbers only; the desktop rule of no secrets in the environment stands.

**Done when.** `apt install ./openalgo-server_<v>_<arch>.deb` on fresh
Ubuntu 22.04 and 24.04 and Debian 12 and 13 installs with no GUI packages
pulled in, `systemctl start openalgo@main` serves the first-run page, and
`apt install` of a newer `.deb` upgrades in place without touching
`/var/lib/openalgo`. `systemd-analyze security openalgo@main` reports no
setting the unit above was meant to have and lacks.

### W9. Native installers that mirror the web's

All scripts share `server/install/lib/common.sh`: timestamped logs in
`/var/log/openalgo-install/`, the web's coloured `log_message`, a
`check_status` helper, `set -euo pipefail`, and detection from
`/etc/os-release` (Ubuntu 22.04 or newer, Debian 12 or newer, compared by
number in `os_release_supported`; a release newer than the tested ones gets
a note; any other distribution, an older release, or Debian testing and
unstable, which have no version number, stops with a sentence pointing to
Docker).

A script downloaded on its own (`common_sh`, the same text in each) uses
the server's installed `common.sh` when it has the `OPENALGO_COMMON_API` the
script needs; else it downloads the one of the release it is about, by its
tag (`refs/tags/v<version>`: `--version`'s, that of `--deb`'s package, else
the latest published). It never takes master's, which may be ahead of the
release: 1.0.14 did. When that release's `common.sh` has another API, the
release's own copy of the script is downloaded beside it and run with the
same arguments. The documented addresses stay on master, so the commands on
the website and in the guides keep working. The other files (nginx, compose,
`openalgo-ctl`) come from the release's signed package (`release_files`).

**`install.sh`** (`sudo ./install.sh`, downloaded from
`raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install.sh`):

1. Asks, in this order: the domain (subdomain detection as the web), the
   Let's Encrypt email, switch the server to IST (only when it is not),
   the trader's OpenAlgo login (step 5), fail2ban for SSH and the sign-in
   (y/N), and, only on a terminal when root may sign in to SSH with a
   password and has a key, whether to make root key-only (y/N).
   Remote MCP is left to the app's own switch (Admin), where the desktop
   already keeps it. Takes `--domain`, `--email`, `--yes` and `--version`
   for unattended runs (used by CI).
2. Swap: a 3 GB swap file below 2 GB of RAM, as the web, without appending
   `vm.swappiness` twice (the web appends it on every run).
3. Packages: nginx, certbot, `python3-certbot-nginx`, ufw, curl, jq. No full
   `apt upgrade` (the web runs one; it is the server owner's call).
4. Downloads `openalgo-server_<version>_<arch>.deb`, its
   `.deb.sigstore.json` and `SHA256SUMS` from the GitHub release (latest
   unless `--version`), verifies the checksum, then the keyless signature
   of `release.yml` (on a version tag or master) with the pinned cosign,
   and that the package is the version asked for, and installs it; an
   unsigned or wrongly signed package is refused, and only `--skip-verify`
   (warned and logged) bypasses the check, as for the image. No git clone,
   no toolchain, no build on the server.
5. Creates instance `main`: `/etc/openalgo/main.conf` with ports 5000 and
   8765, then `openalgo-server config set host_server https://<domain>` and
   `websocket_url wss://<domain>/ws`, then runs `openalgo-server setup` for
   the trader's account and authenticator while the instance is still
   stopped (W6). An existing instance is never
   overwritten: the script offers to back it up first, as the web does.
6. nginx in two phases, as the web: a temporary port 80 site for the
   challenge, `certbot --nginx` (email `admin@<domain>` unless `--email`),
   then the final site from `openalgo.conf.template`: the web's TLS
   settings, security headers and HSTS (plus `Referrer-Policy` and
   `Permissions-Policy`, the same values the app sends, W5), a
   `default_server` on 80 and 443 that closes the connection (`return
   444`) for any name but the domain, so the server's IP address or a
   stranger's domain pointed at it reaches nothing, `/ws` and `/ws/` to 8765,
   `/socket.io/` and `/` to 5000 with the web's timeouts and
   `Connection ""`, the webhook access-log guard, plus
   `client_max_body_size` set to the app's own body limit, and
   `limit_req` per visitor never below the app's own limits: 100 r/s
   (burst 200) on `/api/` (the app's `API_RATE_LIMIT`; the web Docker
   installer's 50 r/s is below the web's own 100) and on `/`, which carries
   the webhooks, the pages' data routes and `/socket.io/` (the web Docker
   installer's 10 r/s refused alerts the app takes, and an alert refused is
   an order lost), at most 40 feed connections at once per address and site
   (`limit_conn`, above the app's 32), and 10
   a minute (burst 10) on `/auth/login` and `/auth/login/totp`, keyed by a
   map that gives a cross-site or same-site request (`Sec-Fetch-Site`) no
   key, so a page on another site cannot spend the trader's allowance
   (S-02). Beyond the web's sites: HTTP/2 in the form the installed nginx
   takes (`http2 on;` from 1.25.1, the `listen` parameter before; web
   517340b83), `client_header_timeout 15s`, `client_body_timeout` and
   `send_timeout` 60 s, OCSP stapling only for a certificate that names a
   responder (Let's Encrypt's name none since 2025, and stapling one makes
   nginx warn), and dot paths refused except `/.well-known/` (the web
   Docker site's rule after web 9aaa5bf0e). `nginx -t` before every
   reload; a failed test restores the old file.
7. `ufw default deny incoming`, allow ssh, every port in sshd's own
   settings (`sshd -T`: `port` and the ports of `listenaddress`) and of
   `ssh.socket` while systemd listens for it (each a number from 1 to
   65535; never a listening process's name, which any program can
   choose), and `Nginx Full`,
   enable. This runs before step 6's certificate (a VPS image with ufw on
   and only SSH allowed made the HTTP-01 challenge time out); SSH is
   allowed before ufw is enabled. `change-domain.sh` lets HTTP, HTTPS and
   SSH in first when ufw is on, and otherwise leaves the firewall alone. A
   failed certificate stops the installer, which says the earlier steps
   stay done and a rerun carries on.
8. The host (`harden_host`, beyond the web): `unattended-upgrades` for the
   security archive only, no automatic reboot
   (`/etc/apt/apt.conf.d/51openalgo-security-updates`, which clears the
   distribution's origins), `needrestart` told never to restart
   `openalgo@*`, Docker or containerd (a restart locks the vault), kernel
   network settings (`/etc/sysctl.d/90-openalgo-hardening.conf`: loose
   `rp_filter`, no ICMP redirects or source routing, SYN cookies, martians
   logged, `kptr_restrict`, `dmesg_restrict`, `fs.protected_*`; forwarding
   and IPv6 router advertisements untouched), and a 1 GB journal cap unless
   one is set. Each is its own file, rewritten only when it differs, and a
   setting the host refuses (a container-based VPS) is a warning.
9. Optional fail2ban (the web's SSH jail: 5 failures in 10 minutes, 1 hour
   ban, `backend = systemd` without `/var/log/auth.log`; the installer's
   own address found as the web finds it, through `sudo`). Beyond the web,
   asked separately (default no), a jail on the sign-in: 10 answers of 401
   to `POST /auth/login` or `/auth/login/totp` in 10 minutes ban for an
   hour, from ports 80 and 443 only. The web keeps nginx jails off because
   its rate limit covers webhooks; this one reads only wrong passwords and
   codes, never 403 or 429, which a cross-site page can make the trader's
   own browser cause. The jail bans the address nginx logs, which behind a
   proxy without `real_ip` is the proxy's, so it is offered only when
   `nginx -T` shows `set_real_ip_from` or `real_ip_header` in no file but
   the OpenAlgo sites' own (a server block inherits them from the http
   level, so a setting elsewhere is refused, naming the file) and every
   site names visitors (`site_signin_sources`): a domain whose DNS answers with one of
   Cloudflare's published ranges needs `real_ip_header CF-Connecting-IP`
   and `set_real_ip_from` covering every one of those ranges in its site
   or the file `openalgo-ctl cloudflare on` writes for it;
   a `set_real_ip_from` wider than /8 (IPv4) or /16 (IPv6), `/0` included,
   keeps the jail off; `unix:` and names are dropped. The question tells
   the trader to say no behind any other proxy or CDN. The sites' proxies
   join only this jail's `ignoreip`; the SSH jail exempts only loopback
   and the installer's own address. **Cloudflare's networks are always in
   this jail's `ignoreip`** (1.0.15, maintainer 2026-12-24), because a domain
   can move behind the orange cloud after the jail was set up, without
   `cloudflare on`: ten wrong passwords then banned one of Cloudflare's
   addresses, and with it every visitor behind it, for an hour. The list is
   the one `cloudflare on` reads (`cloudflare_published`), else the copy in
   `common.sh`; a comment above `ignoreip` names it, so that a newer list
   takes its place and the trader's own additions stay
   (`jail_sparing_cloudflare`). `update.sh` and `cloudflare on` bring it up to
   date in a jail that is on, 1.0.14's included, and reload fail2ban only when
   it changed (`signin_jail_cloudflare`). While Cloudflare's list cannot be
   read, the one in the jail stays, also when the installer runs again. A
   reload keeps the bans there are, so those on Cloudflare's addresses are
   lifted after it (`unban_cloudflare`). **The price:** guesses that come from
   Cloudflare's network are not banned by fail2ban, only slowed by OpenAlgo's
   own sign-in limits (5 a minute for an address, 20 a minute and 100 an hour
   for the account). That holds for a site that is not behind Cloudflare too:
   anyone can send requests from that network, for example with a Worker. In
   1.0.14 such a site's jail banned them.
10. SSH is not changed, except root's password sign-in when the trader
    answers yes to the question in step 1 (`sshd -t` and `sshd -T` checked,
    the file removed if another setting decides).
11. `systemctl enable --now openalgo@main`, waits for `/api/v1/ping`.
12. Prints the URL, the broker redirect URL format
    `https://<domain>/<broker>/callback`, the `openalgo-ctl` commands, and
    what it did to the host (and whether an update waits for a reboot).

**`install-multi.sh`**: asks how many instances and a domain for each (as
the web); instance `i` gets service `openalgo@<name>`, data
`/var/lib/openalgo/<name>`, ports `5000+i-1` and `8765+i-1`, its own nginx
site and certificate; runs `setup` for each.

**`update.sh`** (native and Docker):

1. Finds every instance (systemd units or compose projects).
2. Runs only between 00:30 and 08:00 IST without `--force` (after MCX's
   session, which runs to 23:55; the web's `switch-worker.sh` refuses
   09:00 to 23:30), and refuses a version older than the installed one
   (forward only; going back is the manual restore in `server/README.md`).
3. Gives every instance its proxy secret and a site that sends it (an
   install from before the secret), then copies each data folder to
   `/var/backups/openalgo/<instance>/<timestamp>_update/` with the service
   stopped. The copy lives only for the update (REL-02): it is deleted once
   the instance answers on the new version, or on the old one after a
   rollback; it is kept only when neither comes up.
4. Installs the new `.deb` (signature verified as in `install.sh`) or pulls
   the new image by digest, refused unless the pinned cosign verifies its
   signature and its version label is the version asked for (W11).
5. Starts each instance (migrations run at open), waits for `/api/v1/ping`.
6. **Rolls back** an instance that does not come up: reinstall the previous
   `.deb` or image tag, restore its backup, start it, and say so. The web's
   `update.sh` has no rollback.
7. Once an instance runs the new version (1.0.15), refreshes what the
   release brings besides the program: the nginx settings the sites share,
   from the new package, and on a Docker host, which has no package, the
   copies in `/usr/local/share/openalgo-server` and
   `/usr/local/bin/openalgo-ctl` (`install_tools`, from the release's signed
   package unpacked, fetched and verified before anything stops). They work
   with the version before too, so an instance that was rolled back or is
   stopped needs nothing. 1.0.14 left them at the version of the last
   `install-docker.sh` run; its `update.sh` still does, and the next run of
   the new one brings them even when the image is already current.
8. On a Docker host, after an update in which nothing failed, removes the
   release images nothing uses (`remove_old_images`), never forced: kept are
   the images of every instance's compose files and of every container, the
   one each instance ran before (`<instance>/.previous-image`), and any
   image with a tag of its own. When it cannot tell what is in use, it
   removes none.

**`openalgo-ctl cloudflare on|off`** (1.0.15): whether nginx takes the
visitor's address from Cloudflare for one instance. Off by default. Each
site includes `/etc/openalgo/proxy/<instance>.cloudflare` as a pattern
(`<instance>.cloudflar[e]`), which nginx accepts when there is no such file,
so `on` and `off` write and remove one file and a new domain keeps it.
`upgrade_site` gives older sites the line at the next `update.sh`. The file
trusts `CF-Connecting-IP` from the networks in Cloudflare's own answer
(`api.cloudflare.com/client/v4/ips`, over HTTPS) and from nothing else. An
answer is refused as a whole unless it has IPv4 and IPv6 networks, at most
100, none wider than /12 or /28, none private or this host's, and at least
half of those OpenAlgo knows (`cloudflare_networks`); then the file in place
stays, or the first time OpenAlgo's own copy of the list is used. nginx
refusing the file puts the old one back. `on` again and every `update.sh`
read the list again. There is no timer: a range Cloudflare adds in between
is not trusted, so its visitors share an address in limits until then, which
is the safe way to be out of date.

`on` is refused while the domain does not go through Cloudflare's proxy
(`require_cloudflare_proxy`): Cloudflare lets a Worker set `CF-Connecting-IP`
on a request to a destination its proxy does not serve, and such a request
comes from the published ranges, so any Cloudflare customer could name the
visitor. `status`, `update.sh`, the installers and `change-domain.sh` say so
when it is on without the proxy (`cloudflare_note`), with the command that
turns it off; nothing turns it off by itself, since a DNS answer can be wrong
for a moment. Where this server cannot see the proxy (its hosts file has the
name, or DNS does not answer: `domain_route`), `on` asks the operator, and
without an answer refuses.

**`change-domain.sh`**: gets a certificate for the new domain (nothing else is
touched if certbot fails), copies the nginx site, stops the instance, sets
`host_server` and `websocket_url`, rewrites the site, starts the instance,
and reminds the trader to change the broker's redirect URL. It finds the
site by the instance name it was written with. Like `update.sh` it runs only
between 00:30 and 08:00 IST without `--force`. From 1.0.15 a failure at any
step puts back both addresses, the site and the running instance (an EXIT
trap, so Ctrl+C and a lost session too); `<domain file>.moving` marks a move
from its first change until it is done or undone, so a run after a power
failure, or after an undo that could not finish, knows to carry on
(`server/ci/test-change-domain.sh` stops it at every step). In 1.0.14 nginx
was moved first and the addresses last, so a failure between them left
neither domain working.

**`openalgo-ctl`**: `list`, `status [instance]`, `logs [instance]`,
`restart [instance]`, `backup [instance]`, `setup [instance]`,
`reset [instance]`, for native and Docker installs alike (the web's
`openalgo-status`, `-logs`, `-restart`, `-backup` and `openalgo-ctl` in one).

**Done when.** On fresh Ubuntu 22.04 and 24.04 and Debian 12 and 13 VMs
(amd64 and arm64): `install.sh` with a real domain gives a working
`https://<domain>`; a request by the server's IP address gets no answer; a second
run changes nothing and says so; `update.sh` to a newer build keeps the
account and data; a deliberately broken build is rolled back;
`change-domain.sh` moves to a second domain. `shellcheck` is clean.

### W10. The Docker image and `install-docker.sh`

**`Dockerfile`** at the repository root, three stages, built on Debian 13
(trixie) as the web's is, with a distroless runtime:

```dockerfile
FROM node:22-trixie-slim@sha256:<digest> AS frontend     # npm ci; npm run build (dist/, dist/runner-embedded.js)
FROM rust:1.99.1-trixie@sha256:<digest> AS backend       # cargo build --release --locked
                                                         #   --no-default-features --features server
                                                         # creates /data, owned 1000:1000, mode 700
FROM gcr.io/distroless/cc-debian13@sha256:<digest> AS production
#   COPY --from=backend --chown=1000:1000 /data /data
#   COPY --from=backend target/release/openalgo-server /usr/bin/openalgo-server
#   USER 1000:1000                                  (web issue #1394: pinned UID and GID)
#   EXPOSE 5000 8765
#   HEALTHCHECK CMD ["openalgo-server", "status", "--health"]   (W2; answers while locked)
#   ENTRYPOINT ["openalgo-server"]
#   CMD ["serve", "--data", "/data", "--http", "0.0.0.0:5000", "--ws", "0.0.0.0:8765",
#        "--trusted-proxy", "172.30.0.1", "--proxy-secret-file", "/run/secrets/proxy_secret"]
```

**Why distroless and not `debian:trixie-slim`.** Nothing in the runtime
needs a shell or a package manager: the binary is the entry point, the
healthcheck is the binary (`status --health`, so no `curl`), `setup`,
`reset` and `config` are the binary run in a one-off container with the
instance stopped (`docker compose run --rm --no-deps`, `-it` for setup and
reset; `openalgo-ctl` does it), and
`openalgo-ctl` runs on the host. The binary needs only glibc, `libgcc_s`
and `libstdc++` (the bundled DuckDB is C++), which distroless `cc`
carries; its TLS roots are compiled in (rustls with the webpki roots), and
its time zones come from `chrono-tz`, compiled in too. Distroless has no
shell, no package manager and no setuid binaries, so a foothold in the
container finds nothing to run. Its cost is debugging: there is no shell
to `exec` into, and `openalgo-ctl logs` and `status` are the way in. The
builder is trixie so the binary's glibc matches `cc-debian13`; if that
image is not yet published when W10 starts, the builder and the runtime
move together to bookworm and `cc-debian12`. The web's image keeps a full
Debian with Python and Chromium; this one needs neither (no Chromium: W4).

- **Base images pinned by digest** in all three `FROM` lines, and a
  `docker` ecosystem entry in `.github/dependabot.yml` updates them (it
  has `cargo`, `npm` and `github-actions` today).
- **No secrets in the image**: no build argument, `ENV` or file carries a
  key, token or password, and the image holds no data folder contents
  (`.dockerignore` below). The app reads none from the environment.

The frontend is embedded in the binary by `rust-embed`, so the `dist/` the
`frontend` stage builds is copied into the `backend` stage before
`cargo build`. No Python and no shell start script.

**`.dockerignore`**: `target/`, `node_modules/`, `dist/`, `.git/`, any data
folder, `*.db`, `*.duckdb`, test fixtures not needed to build.

**`docker-compose.yaml`** (reference, and the template `install-docker.sh`
writes):

```yaml
services:
  openalgo-server:
    image: ghcr.io/marketcalls/openalgo-server:${OPENALGO_VERSION:-latest}
    container_name: openalgo-server
    command: ["serve", "--data", "/data", "--http", "0.0.0.0:5000",
              "--ws", "0.0.0.0:8765", "--trusted-proxy", "172.30.0.1",
              "--proxy-secret-file", "/run/secrets/proxy_secret"]
    ports:
      - "127.0.0.1:${HTTP_PORT:-5000}:5000"
      - "127.0.0.1:${WS_PORT:-8765}:8765"
    volumes:
      - openalgo_data:/data
    networks: [openalgo]
    secrets: [proxy_secret]
    user: "1000:1000"
    read_only: true
    tmpfs:
      - /tmp:size=64m,mode=1777,noexec,nosuid,nodev
    cap_drop: [ALL]
    security_opt:
      - no-new-privileges:true
    init: true
    pids_limit: 512
    mem_limit: ${OPENALGO_MEMORY:-2g}
    cpus: ${OPENALGO_CPUS:-2}
    ulimits:
      nofile: { soft: 65536, hard: 65536 }
    logging:
      driver: json-file
      options: { max-size: "10m", max-file: "5" }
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
secrets:
  proxy_secret:
    file: ./proxy-secret
```

- `/data` (the volume, owner-only 700) is the only writable path; the root
  filesystem is read-only and `/tmp` a small `tmpfs`.
- No capabilities: the app binds ports above 1024 and changes no owner.
  `no-new-privileges` and Docker's default seccomp and AppArmor profiles
  apply (the file never sets `seccomp:unconfined` or `apparmor:unconfined`,
  and never `privileged`).
- `init: true` reaps children and forwards SIGTERM; `pids_limit`, the
  memory and CPU limits and `nofile` bound what one instance can take from
  the host (the per-run limits of W4 sit inside the memory limit). The
  `OPENALGO_MEMORY` and `OPENALGO_CPUS` values are compose's own
  interpolation on the host, never read by the app.
- Logs rotate (json-file, 10 MB, five files), so a long-running container
  cannot fill the disk.
- The Docker socket is never mounted, and no container of this setup gets
  it.

One volume holds the whole data folder (the web needs six because its data
is spread over the tree). Ports are published on `127.0.0.1` only, as the
web's installer does (the web's own reference compose publishes on every
interface). No `.env`: settings are in the database and set with
`docker compose run --rm --no-deps openalgo-server config --data /data
...` in `/opt/openalgo-server/<instance>` with the instance stopped (as
`change-domain.sh` does).

**`install-docker.sh`**: the native `install.sh` flow with Docker in place of
the `.deb`: installs Docker from Docker's apt repository (its signing key
checked against Docker's published fingerprint), nginx, certbot and ufw on
the host; writes `/opt/openalgo-server/<instance>/docker-compose.yaml` from the
template with the next free port pair (`5000+n`, `8765+n`, kept across
updates as the web's multi-instance installer does) and its own subnet;
pulls the image by its digest (no build on the server) and, with `cosign`
installed, verifies its signature (W11); same nginx site and certbot flow
with a renewal reload hook; `docker compose up -d`; waits for the
healthcheck; runs `setup` in the container. Several domains on one server
are several runs, each its own folder and compose project.

Docker Desktop on Windows or macOS runs the same image with this compose
file; the installers and HTTPS set-up are for Linux hosts, so there HTTPS
is the trader's own arrangement.

**Done when.** `install-docker.sh` on a fresh Ubuntu 24.04 and Debian 13,
amd64 and arm64, gives a working `https://<domain>`; `docker compose down
&& up -d` keeps the account and data; `update.sh` moves to a newer tag and
back. The running container's user is 1000:1000, its root filesystem is
read-only, its effective capabilities are empty and `NoNewPrivs` is set
(read from `docker inspect` and the host's `/proc/<pid>/status`, since the
image has no shell); the image has no shell, package manager or setuid
file; `hadolint` is clean; Trivy finds no fixable HIGH or CRITICAL
vulnerability outside the reviewed ignore list.

### W11. Publishing the image

- **GitHub Container Registry, `ghcr.io/marketcalls/openalgo-server`**
  (maintainer, 18 December 2026), built natively per architecture as the
  web does. The workflow pushes with GitHub's own `GITHUB_TOKEN`
  (`permissions: packages: write` on the push jobs only): no Docker Hub
  account and no registry secret to hold. The
  `org.opencontainers.image.source` label links the package to this
  repository. One manual step after the first push: GHCR makes a new
  package private, so the maintainer sets it public once, and `docker pull`
  then needs no login. The web publishes to Docker Hub (`marketcalls/openalgo`).
- Tags: on a release tag `v1.2.3`, the image gets `1.2.3`; `1.2` and
  `latest` move to it when the release is published, not on the draft
  (`server-image-latest.yml`); on `master`, `edge` and the short SHA. The
  web tags only
  `latest` and the SHA; a desktop release is a version, and `update.sh` pins
  one, so version tags are needed. A release tags the digest CI built and
  tested for that commit (`docker buildx imagetools create`), never a
  rebuild, as `release.yml` already does for the desktop bundles.
- The image carries OCI labels (version, revision, source), and Buildx
  attaches an SBOM and a provenance attestation.
- **Signed with cosign, keyless**: the workflow signs each pushed digest
  with GitHub's OIDC identity (`permissions: id-token: write`), no signing
  key stored anywhere. The install guide gives the `cosign verify` command
  with the workflow's identity and GitHub's issuer, and the release notes
  give the image digest of each architecture and of the manifest.

**Done when.** A release's image is pullable without login by tag and by
digest, `cosign verify` succeeds against the workflow identity, the SBOM
and provenance are attached (`docker buildx imagetools inspect`), and the
release notes carry the digests.

### W12. CI and release

New jobs in `.github/workflows/server.yml`, called from `ci.yml` and added
to `ci-ok`'s `needs`, so a pull request cannot merge if the server build
breaks. The server build runs on Linux only (Ubuntu 22.04 x64 and ARM64
runners), so no Windows or macOS server job:

| Job | Runner | What it proves |
| --- | --- | --- |
| `server-lint` | ubuntu-22.04, **without** `.github/actions/linux-tauri-deps` | `cargo fmt --check`, `cargo clippy --no-default-features --features server --all-targets --locked -- -D warnings`; the build needs no GTK or WebKit |
| `server-test` | ubuntu-22.04, ubuntu-22.04-arm | builds `dist/runner-embedded.js` first (the other Rust jobs embed a stand-in page with no engine in it, CLAUDE.md), then `cargo test --no-default-features --features server,test-support --locked`: the HTTP contract tests against the golden fixtures, the WebSocket protocol tests, the runner, `EmbeddedHost` and its `Intl` shim and limits (W4), and the W5 and W6 tests, on the server feature set |
| `server-conformance` | ubuntu-22.04 | checks out `marketcalls/openscript` at the commit of the pinned `openalgo-script` version's tag and runs its conformance suite through the embedded host's adapter (W4); fails on any case the desktop's run of the engine passes and the embedded host does not |
| `server-deb` | ubuntu-22.04 (amd64), ubuntu-22.04-arm (arm64) | builds both `.deb`s, checks the glibc baseline, `dpkg-deb --info` shows no GUI dependency, uploads them as artifacts |
| `server-install-smoke` | ubuntu-22.04, ubuntu-24.04, ubuntu-24.04-arm; Debian 12 and 13 in containers | on a fresh runner: `install.sh --yes --no-tls` with the CI `.deb` (a self-signed certificate in place of certbot), the service starts, the account is created over HTTPS (`server/ci/account-checks.sh`): on ubuntu-22.04 from the setup form alone, as on the web, and a second form is refused; on ubuntu-24.04 with `--setup-link`, the link made before the first start, the form refused without it and with a wrong token, the link creating the account once and in no log; the ARM row gives the account with `--admin-user`, `--admin-email` and `--admin-password-stdin` and proves the password is in no install log, process list or journal, the password alone signs in, Profile shows a new authenticator only after the password and never cached, the session cookie's flags, `/api/v1/ping` and a `/ws` subscription through nginx, `systemctl stop` within 60 s, a second `install.sh` run changes nothing, `update.sh` to the same build and back, and the host settings (`server/ci/check-host.sh`: security updates for the security archive only with no reboot, every kernel setting applied, the journal's cap, SSH untouched, `server_tokens off`, HTTP/2, the sign-in limit live and not spent by cross-site requests, the fail2ban jails and the sign-in filter against a real log line; `server-web-scan` runs the same after `install-docker.sh`, forwarding still on). GitHub has no Debian runners, so the Debian rows run in `debian:12` and `debian:13` containers on the Ubuntu runner: the package installs with no GUI dependency, the binary serves, `setup` and sign-in work; systemd, ufw and nginx are proven on the Ubuntu rows |
| `server-docker` | ubuntu-latest (amd64), ubuntu-24.04-arm (arm64), no QEMU | `hadolint`; Buildx with the GitHub Actions cache per architecture; on a pull request `load: true` and test it with the compose file of W10: healthcheck green, user 1000:1000, read-only root, no capabilities, `NoNewPrivs`, `setup`, sign-in, `/api/v1/ping`, a sandbox order through `/api/v1`, `docker stop` within 45 s; Trivy, failing on a fixable HIGH or CRITICAL finding outside `.trivyignore`; on `master` push by digest to GHCR |
| `server-web-scan` | ubuntu-latest | the CI image behind a TLS-terminating nginx in the job (a self-signed certificate, the W9 site): a script of `curl` checks (every security header of W5 on a page, an API answer and an error; the cookie's `Secure`, `HttpOnly` and `SameSite=Lax`; a refused foreign `Host` and IP address; the locked 503 on `/api/v1`; an anonymous request to every non-public route refused, read from the reviewed public-route list in `server/tests.rs`; a foreign `Origin` refused on `/ws`); then an OWASP ZAP baseline scan, failing on any high-risk finding |
| `server-docker-manifest` | ubuntu-latest | after `server-docker` and `ci-ok`'s other jobs on `master`: merge the two digests with `docker buildx imagetools create`, tag `edge` and the SHA, sign with cosign (keyless), attach SBOM and provenance |
| `server-shellcheck` | ubuntu-latest | `shellcheck` on `server/install/*`; the installers against a stubbed host, and the rule that no script pipes into a command that stops reading early (`server/ci/test-*.sh`, which run without a server) |

`.trivyignore` follows CLAUDE.md's rule for advisories: an entry only when
the vulnerable code provably never runs, with the reason and a review date,
and the same ID in `.github/deny.toml` where it is a Rust crate.

**Where each check runs.** The maintainer's Mac (M1 Air, 8 GB, no Docker)
builds the server feature and runs its Rust tests for quick iteration, one
cargo command at a time; every Linux, packaging, install and Docker check
runs in GitHub CI, which is the proof.

Also:

- `code_health.py` and React Doctor run for both builds.
- `release.yml`: the same tag publishes both `.deb`s (from the CI run it
  verifies, as it already does for the desktop bundles), adds them and their
  checksums to `SHA256SUMS`, and tags the image digests of W11 after the
  release gate passes. The release notes gain a "Server" section with the
  image digests and the `cosign verify` command. Each `.deb` is signed
  keyless (`cosign sign-blob`, `<deb>.sigstore.json` beside it), and the
  image is tagged only when its version label is the tag's version.
- `install-smoke.yml`: the server rows join its matrix with the same
  evidence standard ("installs, starts, signs a trader in").
- `security.yml`: `cargo-deny` and `cargo-audit` for the server feature set
  too; Trivy on the published image weekly; `.trivyignore` shared.
- `ci-runner-retry.yml` already covers runner-capacity failures for the new
  jobs.

### W13. Documentation

- `server/README.md`: the install guide (native on Ubuntu or Debian,
  several traders, Docker, updates, domain change, backups, `openalgo-ctl`,
  verifying the image with `cosign`), written for traders as the web's
  `install/README.md` is, and kept true to the scripts (the web's README
  has drifted from its scripts in several places).
- A user guide chapter: "Running OpenAlgo on your own server" (DNS and
  Cloudflare, the broker redirect URL, the SDK base URL, TradingView
  webhooks, TOTP set up with the account, signing in after a restart).
- `CLAUDE.md`: a "Server build" section: the two features, what may not use
  Tauri, the trusted-proxy rule, that "this computer" is `Source::Local`
  and never an address, that the runner's host routes answer only the
  in-process engine on a server, and that a change is not done until both
  builds pass. Its OpenScript decision ("no Rust OpenScript engine until a
  cross-engine conformance corpus exists") gains the server's embedded
  engine.
- `docs/INDEX.md` ("Install and operate" says today there is no server
  install), `README.md`, `docs/architecture.md` (the runner host),
  `docs/user/troubleshooting.md` (locked after restart, port in use, a
  strategy stopped for memory or for a slow bar, certificate renewal,
  Cloudflare 521).

## What stays the same for the trader

- **Locked after every restart** (decided 18 December 2026). As on desktop,
  after the service starts (a reboot, an upgrade, a crash) the vault is
  locked until the trader signs in. Until then `/api/v1` answers 503,
  webhooks and bots do not run and broker sessions do not resume. A trader
  who relies on TradingView alerts must sign in after a server restart. The
  server cannot message them then, because the Telegram, Slack and Discord
  keys are in the vault too: it writes one line to its log.
  This differs from the web, whose keys sit in `.env` and work at once.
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
| **Sign in after every restart.** | Keys sit in `.env`; webhooks work at once after a reboot. | The vault stays locked until the trader signs in (decided 18 December 2026). The server cannot tell the trader on Telegram, Slack or Discord that it is waiting for a sign-in, because their keys are locked too. It writes one line to its log (`headless/serve.rs`), and the user guide says to check `openalgo-ctl status` before the market opens after a reboot at night. |
| **Remote MCP on a server.** | `install.sh` asks whether Remote MCP is on and whether AI clients may place orders. | On a server every MCP client is remote (W5: a proxied caller is never this computer), so the 1.0.13 defaults (Remote MCP off, order placement through it off) apply to all of them. The installer does not ask; the user guide says where the switch is (Admin, Remote MCP). |
| **Agent engines' command sandbox.** | `install.sh` offers bubblewrap so an agent bot's commands run in a box. | Not needed in 1.0.14: the desktop's Agent runs no engine commands yet. When the engines arrive (1.0.15), the server installers offer bubblewrap as the web's does. |
| **Several instances on one host.** | `install-multi.sh` gives each instance its own cookie names (`session<i>`, `csrf_token<i>`). | The desktop's cookie is host-only (`session`, no `Domain`), so instances on different subdomains never share it. Instances are reached by subdomain only, never by port on one host name; the installers enforce that. |
| **Healthcheck.** | Compose checks `/auth/check-setup` with `curl`. | The image's `HEALTHCHECK` is the binary itself, `openalgo-server status --health`, which asks `/api/v1/ping` and counts the locked answer as healthy (W2, W10). |
| **Container hardening.** | A non-root user pinned to UID 1000; otherwise Docker's defaults (a writable root, default capabilities, no resource limits). | Distroless runtime, read-only root, no capabilities, `no-new-privileges`, resource and log limits, signed image (W10, W11). |
| **Registry.** | Docker Hub, `marketcalls/openalgo`. | GHCR, `ghcr.io/marketcalls/openalgo-server`, pushed with GitHub's own token (W11). |
| **Other distributions and cloud platforms.** | `install.sh` handles apt, dnf and pacman; `start.sh` configures Railway and Render from the environment. | Out of scope for 1.0.14 (non-goals): Ubuntu 22.04 or newer and Debian 12 or newer natively, everything else through Docker. |
| **First account.** | The first visitor of the domain creates it. | The same by default (maintainer, 2026-12-22), and the installer says to open the site at once. Opt-in per instance (`--setup-link`, `openalgo-ctl setup-link`): only the holder of a one-time setup link (W6). Or `openalgo-server setup` over SSH. Two-factor sign-in off by default, as on the web. |
| **Chromium.** | In the image for Telegram `/chart`. | No browser anywhere: Telegram charts are native, and OpenScript live runs use the embedded engine (W4). |

## Security on the open internet

The app binds to loopback natively and to the container's own network in
Docker, with ports published on `127.0.0.1`; nginx is the only way in. On top
of W5 and W6:

- Firewall: only 22 (and sshd's own port), 80 and 443 open (ufw). Ports
  5000 and 8765 never exposed. Docker's own iptables rules do not open
  them, because they are published on `127.0.0.1` only.
- TLS from Let's Encrypt, renewed by certbot's timer with an nginx reload
  hook; HSTS; the web's TLS settings; HTTP/2; `server_tokens off`.
- `limit_req` at nginx in front of the app's own per-endpoint limits and
  never below them, the sign-in's not spendable by a cross-site page.
- The host (W9, step 8): automatic security updates without reboots or
  restarts of OpenAlgo, kernel network settings, a capped journal;
  fail2ban for SSH and the sign-in when asked. SSH keys only stays the
  trader's choice: the installers change SSH only to make root key-only,
  asked, when root has a key (the maintainer signs in with passwords from
  several computers). CI checks every setting on the runners
  (`server/ci/check-host.sh`). Optional Cloudflare proxy in front
  (WebSockets are supported); then, with `openalgo-ctl cloudflare on`, nginx
  takes the client address from `CF-Connecting-IP` only for Cloudflare's
  published ranges, and the app still trusts nginx alone.

### The final Docker and web audit (2026-12-21)

An independent audit of `lane114/integration` before 1.0.14 found no high,
five medium and eleven low findings; `lane114/secfix` fixed them:

| Finding | Fix |
| --- | --- |
| M1 any loopback peer but the proxy was this computer | Behind a trusted proxy every other loopback peer is `Tunnel` (W5) |
| M2 the proxy was trusted by address alone; instances shared a user | The per-instance proxy secret, and each unit sees only its own data folder and credential (W5, W8) |
| M3 `/auth/profile-data` showed the TOTP key and QR | `null` on a server; a new key is shown only after the password, once (`/auth/2fa/enroll`, W6) |
| M4 `.deb` checked only against the release's own checksums | Keyless cosign signature from `release.yml`, verified fail-closed with the pinned cosign (W9, W12) |
| M5 strangers filling the account's sign-in budget blocked the owner's password confirmations | A signed-in session counts as standing for change-password, `/auth/2fa/configure` and the device confirmation, so the account's budget no longer holds it; instead each session has its own budget (`server::session_checks`: 5 wrong answers an hour, whatever the address), after which it is signed out. The per-address limits stay |
| L1 the image's default command listened beyond loopback without a proxy | `serve` refuses a non-loopback `--http` without `--trusted-proxy` and `--proxy-secret-file`; the image's command and the compose file pass both |
| L2 helper files from master, Docker from `get.docker.com` | nginx files, the compose file and `openalgo-ctl` come from the release's signed package; Docker from its apt repository with a fingerprint-checked key. The entry scripts and the `lib/common.sh` they bootstrap still come from the branch the trader downloads them from (1.0.15: signed installer assets) |
| L3 a moved version tag went unnoticed | The image's `org.opencontainers.image.version` label must equal the tag (installers and `release.yml`); a package's own Version must equal the version asked for |
| L4 nginx's own error answers had no CSP or COOP | A closed CSP and COOP when the app sent none |
| L5 the TOTP key could reach a log | Setup and reset require standard output to be a terminal as well as standard input; `openalgo-ctl` runs them with `--rm`, so Docker's log of that container goes with it |
| L6 webhook credentials cacheable | `no-store` |
| L7 five update backups kept | `update.sh` keeps only its in-flight copy (REL-02); `openalgo-ctl backup`, which the trader asks for, keeps five |
| L8 Trivy could not see the Rust crates | `cargo auditable` builds the image's and the `.deb`'s binary |
| L9 account rules default to the desktop's | 1.0.15: `serve` sets the server rules before any listener starts; changing the default would put every server-build test on the server rules |
| L10 unbounded embedded runs | At most five live OpenScript runs per instance (a clear refusal), and beside them one short job of each kind (`trading/script_jobs`), `MemoryMax=3G` in the unit |
| L11 no dependency-tree check | Already in `ci.yml` (the server build's `cargo tree -e normal` refuses keyring, ngrok, tauri, wry, tao, gtk, webkit, dbus and more) |

### The checklist

Every line is a "Done when" of the item it names, and the check that proves
it. Nothing ships while a line is open.

**The container (W10, W11, W12)**

- [ ] Multi-stage build, distroless `cc` runtime, base images pinned by digest and updated by Dependabot (W10): `hadolint` in `server-docker`; the `docker` entry in `.github/dependabot.yml`.
- [ ] Runs as 1000:1000 with a read-only root, `/data` (700) the only writable path, no capabilities, `no-new-privileges` (W10): `server-docker` reads `docker inspect` and the host's `/proc/<pid>/status` of the running container.
- [ ] No shell, package manager or setuid file in the image (W10): `server-docker` lists the image's files.
- [ ] Compose sets `tmpfs`, `init`, `pids_limit`, memory and CPU limits, `nofile`, log rotation, `restart: unless-stopped`, ports on `127.0.0.1` only, no Docker socket (W10): `server-docker` runs that compose file and checks `docker inspect`.
- [ ] Healthcheck without `curl`, healthy while locked (W2, W10): `server-docker` waits for "healthy" before `setup`.
- [ ] No secrets in the image, build arguments or environment (W10): `gitleaks` on the tree and a check of the image's history and config in `server-docker`.
- [ ] No fixable HIGH or CRITICAL vulnerability outside the reviewed `.trivyignore` (W12): Trivy in `server-docker` (failing) and weekly in `security.yml`.
- [ ] SBOM and provenance attached, every pushed digest signed keyless with cosign, digests in the release notes (W11): `server-docker-manifest`; `cosign verify` in the release job.

**The web app on the internet (W5, W6, W7, W12)**

- [ ] HSTS, `nosniff`, `Referrer-Policy`, `X-Frame-Options DENY`, a CSP with `frame-ancestors 'none'` and loopback-free `connect-src`, and `Permissions-Policy` on every response, from nginx and from the app (W5, W9): `server-web-scan`'s header checks; unit tests on the server feature set.
- [ ] Session cookie `Secure`, `HttpOnly`, `SameSite=Lax` on the domain (`Strict` would break broker sign-in, W5): `server-web-scan`.
- [ ] Only the configured domain and loopback answer; the IP address and any other name are refused by nginx and by the app (W5, W9): `host_allowed` tests; `server-web-scan`; the W9 install smoke.
- [ ] Client identity only from the trusted proxy; budgets, limits and bans per visitor; the five availability guarantees hold for `Proxied`; a proxied caller is never this computer, `/mcp` included (W5): `source.rs` tests, `availability_guarantees_hold_on_every_surface`, an `/mcp` test through the proxy path.
- [ ] The account from the setup form by the first visitor, then closed for good (a second form refused and counted; two at once create one), or, on an instance that asks for it, only with the one-time setup link (wrong, missing, expired and reused tokens refused and counted; the token in no log), or on the terminal; two-factor sign-in off by default, turned on from Profile only after the password and a code, and then asked at every sign-in before anything opens (W6): HTTP tests on the server feature set (`server_rules`, `services::setup_link`), the command tests (`headless::account`, `headless::two_factor`, `headless::setup_link`), the binary test (`server_binary`), the page's Vitest (`Setup.server.test.tsx`, `ServerTwoFactor.test.tsx`), and the install smoke and `server-web-scan` over HTTPS (`server/ci/account-checks.sh`).
- [ ] Start fresh from the command line only; Remote MCP and its order placement off by default; no tunnel and no LAN toggle in the build (W1, W6, W7): HTTP tests; `cargo tree` in `server-lint`.
- [ ] The feed reached as `wss://<domain>/ws` through nginx with `Origin` checked (W5): `server-web-scan` and the install smoke.
- [ ] Every non-public route refused to an anonymous request, from the reviewed list in `server/tests.rs` (W12): `server-web-scan`.
- [ ] OWASP ZAP baseline through TLS with no high-risk finding (W12): `server-web-scan`.
- [ ] The runner's host routes answer only the in-process engine (W4): an HTTP test that they refuse a request from any socket.

**The review that ends phase 3**

- [ ] The `security-audit` skill run over the server surface (W1, W2, W4 to W12, the installers), its result recorded in `docs/security/`.
- [ ] An independent review by a fresh agent handed the code and the scripts, not this plan's conclusions.
- [ ] Every finding of both fixed, or accepted by the maintainer with its reason, before the release.

## The trader's install, end to end

Native, on Ubuntu 22.04 or newer or Debian 12 or newer (x64 or ARM64):

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install.sh
chmod +x install.sh
sudo ./install.sh                 # asks: domain, Let's Encrypt email, IST, your OpenAlgo login, fail2ban
```

Docker, on Ubuntu or Debian (releases other than the tested ones go on with
a warning; on another distribution run the image with `docker-compose.yaml`
yourself):

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install-docker.sh
chmod +x install-docker.sh
sudo ./install-docker.sh
```

Then, either way: in the broker's developer console set the redirect URL to
`https://<domain>/<broker>/callback`, open `https://<domain>`, sign in with
the TOTP code (the installer set the authenticator up on the terminal) and
connect the broker. On a Windows or
macOS computer the answer is the desktop app; Docker Desktop there can run
the image with the reference compose file, with HTTPS left to the trader.

## Estimate

In Claude Code working hours, plus the time that cannot be compressed. The
maintainer's Mac (M1 Air, 8 GB, no Docker) builds the server feature and runs
its Rust tests; every Linux, packaging, install and Docker check runs in
GitHub CI (W12), so CI time is part of the elapsed time.

| Item | Claude hours |
| --- | --- |
| W1 Cargo features | 3 to 5 |
| W2 `openalgo-server` binary and CLI | 1.5 to 2.5 |
| W3 Server keystore | 0.5 to 1 |
| W4 `EmbeddedHost`: the engine in QuickJS, the `Intl` shim, limits, the conformance adapter | 4 to 6 |
| W5 Trusted proxy (native and Docker), Secure cookie, feed | 2 to 3 |
| W6 `setup` and `reset` from the command line | 1 to 2 |
| W7 Frontend and wording | 1 to 2 |
| W8 `.deb` and systemd unit | 1.5 to 2.5 |
| W9 Native installers (`install`, `install-multi`, `update`, `change-domain`, `openalgo-ctl`) | 4 to 6 |
| W10 Dockerfile, compose, `install-docker.sh` | 2.5 to 4 |
| W11 Image publishing to GHCR | 0.5 to 1 |
| W12 CI and release | 3 to 5 |
| W13 Documentation | 1.5 to 2.5 |
| Container hardening and its CI (W10 to W12: distroless, compose limits, hadolint, Trivy gate, cosign, the container test) | 1.5 to 2.5 |
| Web hardening and its CI scan (W5 to W7, W12: headers, Host allowlist, the `Source::Local` rule, the setup link and optional TOTP, `server-web-scan` with ZAP) | 3 to 4 |
| Security review: the `security-audit` skill pass and the independent review that ends phase 3 | 3 to 5 |
| Gaps against the web (above) | 1 to 2 |
| **Total** | **34.5 to 56** |

The 17 December estimate was 27 to 45. Since then: W4 became the embedded
engine (4 to 6, was 3 to 5 with the Chromium bundling, now dropped), and
the 18 December security requirements added container hardening (1.5 to
2.5), web hardening (3 to 4) and a deeper review (2 to 3 on top of the
existing 1 to 2).

After W1 and W2 land, the Rust items (W3 to W7) and the packaging items (W8
to W11) are independent and can run in parallel worktrees (the
`parallel-work` skill), which brings the elapsed time to about 15 to 22
hours, CI waits included.

Not in Claude hours:

- The maintainer's review of W5, W6 and the installers (who can reach a
  trading account over the internet): about 4 to 6 hours.
- Real servers: a fresh Ubuntu or Debian VPS on amd64 and one on arm64 with
  a real domain, for the certbot path CI cannot exercise.
- One full trading day on such a server with a real broker, in sandbox and
  then Live, watching descriptors and memory (`perf::endurance`), with at
  least one OpenScript run on the embedded engine.
- CI time for every job on every platform.

## Phasing

The maintainer's three phases, all in 1.0.14:

| Phase | Items | Result |
| --- | --- | --- |
| 1. It runs without a window | W1, W2, W3, W4 (the embedded engine) | `openalgo-server serve` works on Linux behind loopback, live OpenScript runs included, the conformance suite green through the embedded host |
| 2. Safe on the internet | W5, W6, W7, the web hardening of W5 and W6, and the time-zone fix in the gaps above | Usable through nginx on a domain, the account made on the setup form (or with the opt-in setup link) |
| 3. Ship it | W8 to W12, then the security review | `.deb` for x64 and ARM64 on Ubuntu and Debian, the hardened and signed Docker image on GHCR, installers, proven in CI; every checklist line closed |
| Throughout | W13 | Each phase ships with its docs |

Within phase 1, W1 and W2 come first; W3 and W4 then run in parallel.

## Open questions for the maintainer

1. **Locked after restart.** Decided (18 December 2026): the desktop rule
   stays. Nothing runs until the trader signs in, and the restart-waiting
   alert stays.
2. **Product identity.** Decided (18 December 2026): `server`. W7 records
   that OpenAlgo Mobile 0.2.x reads any value but `desktop` as OpenAlgo web
   and would judge `1.0.14` against web's feature floors, so a Mobile
   release that knows `server` goes first, or the fallback in W7 is used.
3. **Release version.** Decided: 1.0.14 (maintainer, 17 December 2026).
4. **Account setup.** Decided (22 December 2026): the web's first-visitor
   setup form by default; the one-time setup link is an opt-in per
   instance (W6).
5. **Names.** Decided (18 December 2026): `openalgo-server` for the binary,
   the package and the image, published as
   `ghcr.io/marketcalls/openalgo-server` with GitHub's own token (W11).
6. **Chromium.** Answered by the 18 December decision: no browser is
   needed. OpenScript live runs use the embedded engine (W4) and Telegram
   charts are native, so neither the `.deb` nor the image carries Chromium.
7. **Native distributions.** Ubuntu 22.04 and 24.04 and Debian 12 and 13
   are the native targets (18 December 2026; on 21 December any newer
   Ubuntu or Debian release too, with a note, 26.04 and 26.10 included), with Debian checked in CI
   containers. Should `install.sh` also handle the RHEL family (dnf) as the
   web's does, or do those stay Docker-only? And should the Debian rows get
   real VMs before the release, beyond the CI containers?
8. **The environment-variable rule.** CLAUDE.md says the app reads no
   environment variables but three. The server reads flags only; the
   systemd `EnvironmentFile` is expanded by systemd into flags, and the
   compose file's `OPENALGO_VERSION`, `HTTP_PORT`, `OPENALGO_MEMORY` and the
   rest are interpolated by Docker Compose on the host; the app reads none
   of them. Confirm that is acceptable.
9. **TOTP required on the server.** Decided 2026-12-21: optional and off
   by default, as on the desktop and the web; the trader turns it on from
   Profile (after the password) or on the terminal, and the docs recommend
   it for a server on the internet (W6).
