# Chart sync on the desktop

`/trading` saves its chart setup (the on-screen grid, the interval
favourites, the custom indicator ids and one drawings document per context,
pane and instrument) to the desktop, and reads it back, through
`/chart-sync/api/*`. The design and its reasons are the web's
`docs/prd/chart-sync.md` (OpenAlgo web `2d9f2fc1a`, synced at `1c88438ec`);
the desktop ports it byte-compatible on the wire: same routes, query
parameters, JSON keys, reason codes, status codes, headers, ETag formats,
limits and merge rules. The carried page (`src/hooks/useChartSync.ts`)
therefore talks to the desktop unchanged.

Code: `src-tauri/src/trading/chart_sync/` (start at its `mod.rs`), routes in
`src-tauri/src/server/routes/chart_sync.rs`, tables `chart_sync_state` and
`chart_sync_drawings` in `openalgo.db` (migration `104_chart_sync`, after
device sign-in's `103_device_auth`). Fixtures shared with
the page's own Vitest tests: `src-tauri/tests/fixtures/chart_sync/`.

## Routes in this build

| Method | Path | Access | Window |
| --- | --- | --- | --- |
| PUT | `/chart-sync/api/state` | signed-in session and the CSRF token | 60 a minute |
| GET | `/chart-sync/api/summary` | signed-in session | 30 a minute |
| GET | `/chart-sync/api/state?v=&budget=` | signed-in session, or a device with Charts | 60 a minute |
| GET | `/chart-sync/api/modules/{sha256}` | signed-in session, or a device with Charts | 300 a minute |
| GET | `/chart-sync/api/instrument?symbol=&exchange=` | a device with Charts only | 120 a minute |
| GET | `/watchlist/api/device/lists` | a device with Charts only | 60 a minute |

A device signed in with Charts (`read:charts`, device sign-in) reads on its
access token alone (`Access::SessionOrDevice` and `Access::DeviceOnly`,
`device_auth::guard`): with a Bearer header the token decides and the
cookie beside it is ignored; without one the two shared reads are the
session's, and the two device reads are the guard's 401 whatever cookie or
API key comes with them. Every device refusal is the guard's (401
`invalid_request` or `invalid_token`, 403 `insufficient_scope` naming
`read:charts`, `WWW-Authenticate`, `no-store`). A device's window is its
grant's; a session's is its own (both under a keyed digest).

What a device gets differs from the session's read in one way, as on the
web (OpenAlgo 2.0.3.7 with app 0.2.0): its manifest lists no custom
JavaScript indicator (each is skipped as `not_on_devices`, after any
other skip of the same file, sorted by file), its digest and so its ETag
are those of that listing (editing an indicator leaves a device's ETag
alone), and its module read serves OpenScript sources as plain text and
answers an indicator's hash with a 404 `not_on_devices`, never its bytes.
Instrument facts are `/openscript/instrument`'s (one rule for the query,
`trading::names::instrument_query`) and, like every chart sync reply to a
device, searched for every credential before they leave (503
`check_unavailable` otherwise). The watchlists reply (web `66c9fb502`) is
`{"version": 1, "lists": [...]}` in display order with the strong ETag
`"wl1-"` and 32 hex characters of its SHA-256, and chart sync's read
headers; it holds lists and symbols only and, as on the web, is not
searched.

Discovery's `chart_sync` and `watchlists` blocks, `read:charts` in
`scopes_supported` and in OpenAlgo Mobile's defaults, and Charts on the
approval page all follow one switch, `trading::chart_sync::discovery::OFFERED`;
a test pins it to these routes' access levels
(`server/tests/chart_sync_devices.rs`). `devices_reading` in the summary
and the save reply is device sign-in's own read of live grants holding
Charts, uncached, so a sign-out, a narrowing refresh or a password change
counts at once. Through the built-in ngrok tunnel only the four GETs above
reach the app (`server::tunnel::reach`); there a session cookie alone is
refused, so only a device's token reads.

## Where the desktop differs, and why

| Difference | Why |
| --- | --- |
| Times are stored as the wire text (`2026-11-28T11:12:40Z`, UTC, to the second) | They sort as they read, which eviction and pruning rely on, and every reply carries them as they are. They are instants the page and a phone compare, never shown to a trader. |
| A lone surrogate escape (half an emoji a browser cut, `\ud83d`) becomes `\ufffd` before the body is parsed | serde_json refuses an unpaired surrogate, which would turn the whole save into a 400 the page treats as final. The label shows the replacement character a browser draws anyway. The web stores the escape. |
| A body nested deeper than 127 levels is a 400 | serde_json stops there; the web skips a part deeper than 64 and refuses only at Python's recursion limit. Only a crafted body gets there (the page checks depth 64 before it sends). |
| Values are counted while the body is parsed, and parsing stops at 250,000 | Count before allocating (CLAUDE.md): a 1 MiB body can hold about half a million values. The web counts after removing private names; a browser's setup holds none, so the two agree on every save the page makes. |
| Floats are parsed without serde_json's `float_roundtrip` | A rare drawing coordinate can be stored one unit in the last place from what the browser sent; numbers print in serde_json's shortest form, Python's in most cases but not all (`1e-7` where Python writes `1e-07`). The stored text is the server's own; the page's fingerprints are its own FNV over its own text. |
| The credentials searched are the desktop's whole inventory, a superset of the web's six sources (TOTP seed, ngrok authtoken, Agent keys, Flow webhook tokens and secrets, Chartink and legacy strategy webhook ids, the Telegram copy of the API key), each under one of the web's six kinds | Every one sits behind the same password on the desktop and would leak the same way into a chart setting or an indicator. The data key and the API-key pepper are never text, so they are not searched. A test holds the list against `key_vault::drop_encrypted_values`. |
| While OpenAlgo is locked the answer is 503 "Sign in to OpenAlgo to sync the chart setup..." with no reason | Nothing can be decrypted, so nothing can be checked; the web's "generate the API key again" would be wrong advice (design review m9). |
| The CSRF refusal under `/chart-sync/api/` is the chart sync sentence with `reason: "csrf"`; a save without the header token is refused at once | The page resends a save once, with a fresh token, only on that reason. The desktop's global refusal carries none. |
| A save without a session meets the CSRF check first (400 `csrf`), not the session's 401 | The desktop checks CSRF before the session guard for every route, as the web does with CSRF on; nothing is stored either way. |
| The 401 for no session is the desktop's `Not authenticated` (web: `session_expired`) | The page reads only the status. |
| A wrong method under the namespace is a JSON 405 with `reason: "method_not_allowed"` and `Allow` | The web answers Werkzeug's HTML 405 there. An unknown path keeps the app's JSON 404, as on the web. |
| Rate windows are per browser session, under a keyed digest | The desktop's limiter is keyed by address; per session, no other browser of the account (one on the network included) can spend the desktop window's (design review m4). The web counts per account. |
| A chart module 404 never counts toward the 404 auto-ban (`services::monitor::HandledNotFound`) | A reader asking for a stale hash is not a scanner; the web's views never `abort()` for the same reason (design review M1). Routing 404s still count. |
| The PUT and summary replies are written with sorted keys | Flask's `jsonify` sorts them (design review m3). The state reply keeps the web's assembled order. |
| `writer.openalgo` is the desktop's version | - |
| The compressed-reply and module caches are cleared at logout with every other cache | KEY-01 cache rules (`docs/port/no-keychain.md`). |
| No separate startup table creation | The desktop runs its numbered migrations at every open. |
| A device's `not_on_devices` sentence says the indicators "run in OpenAlgo Desktop" (web: "on the OpenAlgo web") | It names the app the trader has. The reason code is the web's. |
| An instrument symbol is held to Python's `isprintable` without Unicode's tables: control, format, separator (but the ASCII space), private-use and noncharacter code points are refused, unassigned ones pass | Rust has no general-category table in `std`, and no dependency is worth it for a symbol that then matches no instrument (design review m13). `/openscript/instrument` takes the same rule, which was `is_control` alone before. |
| The state reply reads in a deferred read-only snapshot (on `db::sqlite::transaction_guard`'s allowlist); a save opens `BEGIN IMMEDIATE` before its first read | The desktop's SQLite rules. |
