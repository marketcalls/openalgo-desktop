# The app's lifecycle, health and logs

From installing to quitting: where OpenAlgo Desktop runs, what happens when it
starts, stops, sleeps, wakes and updates, and how the trader sees whether it
is healthy.

## Scope

- In: supported systems, the two ports, access from other devices, start and
  quit, sleep and wake, the data folder and its upgrades, in-app updates, the
  Health and Diagnostics pages, the traffic, latency and error logs, and the
  main navigation.
- Out: what stays locked until sign-in and how requests are told apart
  ([sign-in-and-security.md](sign-in-and-security.md)), the broker feed and
  its reconnects ([market-data.md](market-data.md)), square-offs and schedules
  after a sleep ([strategy-module-rms.md](strategy-module-rms.md)), installing
  and updating a server ([server-build.md](server-build.md)).
- Both builds, unless a line says desktop.

## Requirements

### Where it runs

- **FR-APP-01** The Windows (x64 and ARM64), Apple Silicon and `.deb` (x64 and ARM64) installers are installed, started and signed in to on their own system before a release; the AppImages are started, and the Intel Mac app is built and checked against the oldest macOS it claims. (`.github/workflows/install-smoke.yml`)
- **FR-APP-36** The Mac app asks for macOS 13.3 or later, so an older macOS refuses it with its own message; up to 1.0.14 it opened there with a blank window. (`src-tauri/tauri.conf.json`)
- **FR-APP-40** A file the trader saves from a page of the app window, an export or a chart, is in their Downloads folder and replaces no file there. On a Mac a file that could not be saved is told to them, and no other page in that window can save one. (`src-tauri/src/commands/downloads.rs`)
- **FR-APP-41** What the trader presses reaches OpenAlgo at once while the computer has no internet, since OpenAlgo runs on the same computer. Nothing is kept back and done by itself once the internet is back. (`src/app/providers.tsx`)

### Addresses and ports

- **FR-APP-02** The app and API listen on `127.0.0.1:5000` and the feed on `127.0.0.1:8765` until the trader changes the ports or turns on access from other devices. (`src-tauri/src/config.rs`)
- **FR-APP-03** When a port cannot be opened the trader is told which one, why (another program holds it, or Windows reserved it) and what to do, and nothing quietly moves to another port. (`src-tauri/src/server/mod.rs`)
- **FR-APP-04** The Server Settings page checks ports before it saves them: 1024 or higher, different from each other, and free. (`src-tauri/src/server/routes/settings.rs`)
- **FR-APP-05** Saving says what applies now and what waits for a restart: the feed moves within seconds, the app's own address at the next start. (`src-tauri/src/server/routes/settings.rs`)
- **FR-APP-06** Turning on access from other devices opens both ports to the network, and the page says that anyone on it can reach OpenAlgo and that the traffic is not encrypted. (`src/pages/settings/ServerSettings.tsx`)
- **FR-APP-07** Server Status shows each part of the app with its real state and, for a problem, what to do. (`src/components/desktop/ServerStatusCard.tsx`)

### Quitting (the desktop window)

- **FR-APP-08** Closing the window (or Quit in the macOS menu) asks first when something runs or waits: it names the Live and sandbox work, the alerts and schedules that will be missed, and that the keys lock. With nothing running it quits at once. (`src-tauri/src/services/lifecycle/quit.rs`)
- **FR-APP-09** One question at a time: a second close while it is open does nothing, and a window that was kept asks again next time. (`src-tauri/src/services/lifecycle/quit.rs`)
- **FR-APP-10** Quitting stops every background task and releases the ports; nothing is closed at the broker. (`src-tauri/src/startup.rs`)

### Sleep and wake

- **FR-APP-11** After a sleep of more than 30 seconds the app notices the wake within a second, on Windows, macOS and Linux alike. (`src-tauri/src/services/lifecycle/wake.rs`)
- **FR-APP-12** On a wake the broker feeds reconnect at once and the orders are checked with the broker. (`src-tauri/src/services/lifecycle/wake.rs`)

### The data folder

- **FR-APP-13** One running copy per data folder: a second one is refused before it reads anything. (`src-tauri/src/db/upgrade.rs`)
- **FR-APP-14** The data folder and its files are readable by their owner only (macOS and Linux). (`src-tauri/src/security/fsperm.rs`)
- **FR-APP-15** An upgrade copies every store before it changes anything, and changes nothing when the copy cannot be made. (`src-tauri/src/db/upgrade.rs`)
- **FR-APP-16** When an upgrade fails, every store is put back as it was, the older version can open the folder again, and the start-up page says so. (`src-tauri/src/db/upgrade.rs`)
- **FR-APP-17** No copy outlives a good start: it is deleted once the new version has opened the data, so nothing the trader deletes later survives in it. (`src-tauri/src/db/upgrade.rs`)
- **FR-APP-18** An older version refuses a folder a newer one has opened, and leaves it untouched. (`src-tauri/src/db/upgrade.rs`)

### Updates (desktop)

- **FR-APP-19** The app tells the trader about a newer release at start and on Check for Updates, and downloads nothing until they choose Update. (`src-tauri/src/services/update/service.rs`)
- **FR-APP-20** An update is installed only when its signature is the maintainer's and was made for the version offered. (`src-tauri/src/updater.rs`)
- **FR-APP-21** Only a newer release is offered: never the same or an older version, and a pre-release only to a pre-release copy. (`src-tauri/src/services/update/release.rs`)
- **FR-APP-22** Before the restart the trader confirms what it would interrupt, and is asked again when something new has started since. (`src-tauri/src/services/update/service.rs`)
- **FR-APP-23** A copy that cannot replace itself (a `.deb`) says so and links to the release page. (`src-tauri/src/services/update/release.rs`)
- **FR-APP-24** Only the signed-in trader can check for, install or cancel an update, and only the app's own window restarts into it. (`src-tauri/src/server/routes/update.rs`)

### Health and diagnostics

- **FR-APP-25** The app samples its own memory, open files, threads, database connections and database sizes once a minute, and raises an alert when a level is crossed. (`src-tauri/src/services/health_service.rs`)
- **FR-APP-26** The Health page never shows PASS without a recent measurement: a missing, unreadable or old sample shows UNKNOWN with the reason and its age. (`src-tauri/src/services/health_service.rs`)
- **FR-APP-27** Health shows what was missed: market data a reader skipped, records that were not saved, and orders the broker never confirmed, which the trader settles there. (`src/pages/HealthMonitor.tsx`)
- **FR-APP-28** Health shows each database's size and how fast it grows. (`src/components/desktop/health/AppHealthCards.tsx`)
- **FR-APP-29** Diagnostics runs checks and writes a report to send with a support request; the report holds no key. (`src-tauri/src/server/routes/admin.rs`)

### Logs

- **FR-APP-30** The traffic log keeps each request's time, address, method, path, status, duration and the reason of a refusal, never its query, its body or a webhook's secret. (`src-tauri/src/services/monitor.rs`)
- **FR-APP-31** The latency page shows orders apart from every other call, with the broker's time apart from the app's own. (`src-tauri/src/services/latency_service.rs`)
- **FR-APP-32** The log never holds an API key, a token, a password or an authenticator secret; browser errors are cleaned before they are kept, and equal ones are grouped. (`src-tauri/src/services/error_log.rs`)
- **FR-APP-33** Every log has a time limit or a row limit, and the pages that show logs, and their exports, are for the signed-in trader only. (`src-tauri/src/db/sqlite/monitor/mod.rs`)

### Navigation and theme

- **FR-APP-34** Every signed-in page has the same frame: the side menu lists every page once, in seven groups (Home, Books, Terminals, Tools, Automate, Data, System), and Holdings and Leverage only for a broker that has them. On a phone Dashboard, Orderbook, Positions and Charts sit at the bottom of the screen, with a Menu button that opens the same groups. The account menu holds the account's own pages, and the other pages only where neither menu is on the screen. (`src/config/navigation.ts`)
- **FR-APP-37** The side menu can be folded to its icons, starts folded on a screen narrower than 1280 pixels, and stays as the trader left it. The button is at the top of the menu; folded, the logo is the button. (`src/components/layout/AppChrome.tsx`, `SideRail.tsx`)
- **FR-APP-39** A scroll bar shows only while it is in use: while its list scrolls, and while the mouse is on it. It keeps its place, so nothing on the page moves. (`src/lib/scrollbars.ts`)
- **FR-APP-38** A trader who prefers the menu along the top turns it on under Profile, Theme, Navigation; it leads to the same pages. (`src/components/layout/AppChrome.tsx`)
- **FR-APP-35** Analyzer mode always looks different from Live: its dark palette is used whatever theme the trader chose. (`src/stores/themeStore.ts`)

## Limits and defaults

| What | Value |
| --- | --- |
| App, API, callbacks, MCP | 127.0.0.1, port 5000 |
| Market data feed | 127.0.0.1, port 8765 |
| Development builds | ports 5500 and 8766 |
| Names listed in one quit sentence | 5, then "and N more" |
| Sleep noticed | after a gap of more than 30 seconds, looked at every second |
| Left-over backups kept | 3 at most; none after a good start |
| Update check | 15 seconds after start; 30 seconds at most |
| Update download | 30 minutes at most |
| Health sample | every 60 seconds; UNKNOWN once it is older than 120 |
| Alert levels, high and critical | memory 500 and 1,000 MB; open files 700 and 900 (Windows handles 5,000 and 10,000); database connections 10 and 20; threads 200 and 400 |
| Traffic log | 30 days, 100,000 rows |
| Error log | 30 days, 5,000 rows |
| Health samples | 7 days, 20,000 rows |
| Sign-in history | 365 days, 10,000 rows |
| Latency log | 200,000 rows; calls other than orders 7 days |
| Order and analyzer logs | kept |
| Request body | 1 MB |

## Different from OpenAlgo web

- The trader changes ports and access in the app, not in `.env`.
- The app asks before it quits. The web is a server that nobody closes by
  accident.
- An upgrade makes its own backup and puts it back when it fails. The web's
  migration scripts change the database in place.
- Updates arrive as a signed release inside the app, not as `git pull`.
- Health is about one app and is shown only to the signed-in trader. The web's
  health address is open to everyone, for load balancers.
- The traffic log says why a request was refused. The web fills that column
  only for an exception in its own code.

## Related

- Scenarios: [app_lifecycle.feature](../bdd/app_lifecycle.feature),
  [monitoring_and_health.feature](../bdd/monitoring_and_health.feature)
- [health-monitoring.md](../health-monitoring.md): every figure on the Health
  page
- [data-upgrades.md](../port/data-upgrades.md): backup, restore and refusal in
  detail
- [updates.md](../release/updates.md): how a release reaches installed copies
- [updating.md](../user/updating.md) and
  [troubleshooting.md](../user/troubleshooting.md) for traders
- [System requirements](../userguide/03-system-requirements/README.md),
  [latency](../userguide/25-latency-monitor/README.md) and
  [traffic logs](../userguide/26-traffic-logs/README.md)
- [known-residuals.md](../security/known-residuals.md): risks accepted, and why
