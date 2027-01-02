# No OS keychain: the key vault in openalgo.db (KEY-01)

Maintainer decision, 2026-10-13. Binding for macOS, Windows and Linux alike.

## Why

Earlier builds kept the data-encryption key and the API-key pepper in the
operating system's keychain (macOS Keychain, Windows Credential Manager,
Linux Secret Service), falling back to a password-derived key in
`vault.json` only where no keychain existed. Unsigned builds change their
code identity on every update, so macOS asked for keychain access again
after each one, and a refused prompt locked the trader out of the account
("OpenAlgo cannot open your system keychain..."). This is finding KEY-01.

## The decisions

1. Every platform behaves the same: no keychain for new installs, and no
   keychain use after the one-time move of an existing install.
2. The keys are protected by the trader's OpenAlgo login password
   (Argon2id). The wrapped key material lives in `openalgo.db`, not in a
   separate file and not in a keychain. A copied database is useless
   without the password.
3. The keys are unlocked at sign-in and kept, with the values decrypted
   with them, in memory until logout or until the app quits. Then they are
   wiped (zeroized) and every cache is cleared.
4. Caching follows the web (`database/auth_db.py`,
   `utils/thread_safe_cache.py`): every cache is bounded with a TTL;
   readers fill through the generation they read before their query;
   writers clear after their commit.
5. Existing keychain installs move their keys once, at the first sign-in
   with the new build. Existing password-mode installs move `vault.json`
   the same way. Every step is crash-safe.

Accepted consequences, explained to the trader on the sign-in page, in
README and in `docs/user/troubleshooting.md`:

- Until the trader signs in after OpenAlgo starts (and after a logout),
  `/api/v1`, the market data feed, webhooks, AI clients (MCP) and the broker
  session are unavailable.
- A forgotten password cannot be recovered. Setting a new one keeps the
  account, settings and history; broker keys are entered again, a new API
  key is issued, and two-factor login (TOTP) is set up again.

## The vault

Migration `082_key_vault` (`src-tauri/src/db/sqlite/key_vault.rs`):

```sql
CREATE TABLE key_vault (
    id INTEGER PRIMARY KEY CHECK (id = 1),   -- one row
    version INTEGER NOT NULL,                -- 1
    kdf TEXT NOT NULL,                       -- 'argon2id-m19456-t2-p1'
    salt TEXT NOT NULL,                      -- base64, 16 random bytes
    nonce TEXT NOT NULL,                     -- base64, 12 bytes
    ciphertext TEXT NOT NULL,                -- AES-256-GCM(data key || pepper)
    source TEXT NOT NULL,                    -- setup | keychain | vault_file | legacy_file | fresh
    keychain_cleanup TEXT NOT NULL DEFAULT 'none',  -- none | pending | done | failed | abandoned
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
```

- Key encryption key: Argon2id(password, salt) with m = 19 MiB, t = 2,
  p = 1, the parameters of the password hash. It is zeroized after use.
- Wrapped: the 32-byte data key followed by the 32-byte pepper, sealed with
  AES-256-GCM under associated data `openalgo:v1:vault` (the same as the
  retired `vault.json`, so the two formats wrap identically).
- A new salt on every wrap. A damaged row (unknown version or KDF, bad
  base64, wrong length) is an error, never read as a wrong password.
- `source` and `keychain_cleanup` are bookkeeping, not secrets: where the
  keys came from, and whether old keychain entries are still to be deleted.

The password hash (`users.password_hash`, Argon2id with the pepper) sits in
the same database. A password change rewrites the hash and the wrapping in
**one SQLite transaction**, so no state exists in which one changed and
the other did not. The file staging of the old password mode
(`vault.next.json`, promote, roll back, settle at sign-in) is gone.

What is encrypted with the data key (AES-256-GCM, associated data bound to
table, column and row): the TOTP secret, the OpenAlgo API key (for the API
Key page), saved broker keys, stored broker sessions, the Telegram bot token
and linked users' API keys, the Slack and Discord tokens of the Agent's chat
apps (`ag_secret`, beside the Agent's other keys), and the WhatsApp session. The API key's lookup
index and hash, and the password hash, use the pepper. MCP tokens and
webhook addresses are SHA-256 digests and need no key.

## Lock and unlock

| Moment | Keys in memory | What happens |
| --- | --- | --- |
| App start | no | No keychain call, no decryption. The database is opened and migrated; the vault row is not opened. |
| Sign-in, password step | staged, not installed | The install's key state is read first, without the name or the password (see "What a sign-in tells"). The vault is unwrapped with the typed password and the stored hash is checked with the pepper it carries. A failure installs nothing, and every way out costs the same two Argon2 runs. With TOTP required the unwrapped keys wait in the pending sign-in (a 5-minute browser session) and are used only to check the code; the session poll drops them once the 5 minutes are over. |
| Sign-in completes (session issued) | yes | Installed in the same step that issues the signed-in session (`issue_if_current`, so a password change racing the sign-in voids both). Then the stored broker session resumes, and Telegram and WhatsApp start if they were on. |
| Account setup | no | New keys, the vault, the account and its API key in one transaction, then the keys leave memory: the setup page sends the trader to sign in, and the keys come back with that session like every other time. (Only the test harness, which opens unlocked, keeps its own.) |
| Second device signs in | yes (unchanged) | The password still unwraps the vault; the keys in memory are the same. |
| Logout | wiped | Every browser session ends; the broker session is revoked (memory first); the keys are dropped (the raw key and pepper are zeroed when the last copy goes, the AES key schedule too with `aes/zeroize`) together with every browser session, under the lock a sign-in issues its session under (`lock_with`), so no session issued during the revoke outlives its keys; Telegram and WhatsApp end as at an app exit, keeping their "on" setting, and come back at the next sign-in; every cache is cleared after the lock, and `on_logout` runs on every broker adapter, not only the logged-in one. The lock bumps the credentials generation, so a sign-in that was being checked when the logout landed gets no session. |
| App quit | wiped | Process exit; the shutdown path runs the same lock. |
| Password change | yes (unchanged) | Hash and wrapping in one transaction; every browser session ends (as before) and every cache is cleared. Every device is signed out and every chat app is unpaired from the Agent's bots in the same transaction. The keys do not change, so they stay. |
| Forgotten password (Set a new password) | no | New keys, new wrapping, new hash, encrypted values dropped and every chat app unpaired from the Agent's bots, in one transaction. The trader signs in with the new password. |
| Account reset | no | As before, plus the vault row is deleted and every chat app unpaired from the Agent's bots in the same transaction. |
| 03:00 IST boundary | yes | As before: the broker session ends and every browser session ends. The keys are not wiped: the maintainer's rule is logout or quit. A trader who wants the API off overnight logs out. Recorded as a deliberate choice. |

While locked:

| Surface | Answer |
| --- | --- |
| `/api/v1/*` | 503 with the web's envelope: `{"status": "error", "message": "Sign in to OpenAlgo to use the API. The API is off after OpenAlgo starts and after you log out, until you sign in again."}`. Checked in the `/api/v1` layer after the rate limit and before any key check; nothing counts against the caller. Deviation from the web, which has no locked state: a distinct 503 tells a client the key was not even checked (a wrong key stays 403). |
| `/mcp` (HTTP) | The token is checked first (a digest lookup that needs no key), then 503 `{"error": "locked", "error_description": ...}`. Open event streams end at the next keepalive. |
| MCP stdio (`openalgo-desktop mcp`) | The forwarder shows the same sentence as the tool's answer (`isError`), never "the answer was lost". |
| Market data feed (`authenticate`) | The web's error frame, `AUTHENTICATION_ERROR`, with the locked sentence; the socket stays unauthenticated; nothing counts. |
| Strategy and Chartink webhooks | The address is checked first; a valid one gets 503 with the locked sentence (in each webhook's own error shape). Nothing is placed. |
| Broker resume | Runs only after a password sign-in has installed the keys; before that the stored session cannot be decrypted and nothing resumes. |
| Telegram and WhatsApp bots | Not started until sign-in; stopped at logout. |
| The Agent's bots in Slack and Discord | Connected at sign-in and not before; closed, and waited for, at logout, before the keys go (`agent::chat_apps::connect`). |

## The OpenAlgo server (docs/server-build.md, W3)

`openalgo-server` opens with `NoKeyStore`, a keystore that holds nothing:
every read finds no key, so the move below never starts, and nothing asks
a keychain or a Secret Service on D-Bus. The server build does not link
the `keyring` crate at all (an optional dependency of the `desktop`
feature; CI's `server-build` job fails if `keyring` or a D-Bus crate is in
the server's `cargo tree`). The vault is the desktop's: the keys come with
a sign-in and leave at the logout.

## Migration of existing installs

The state at start-up is read from the folder and the database, never from
the keychain:

```
                       +-------------------------------+
                       | users row?                    |
                       +-------------------------------+
                         | no                   | yes
                         v                      v
                    NoAccount            key_vault row?
                 (setup makes the        | yes      | no
                  vault; 0 keychain      v          v
                  calls)              Vault     vault.json or vault.next.json?
                                                 | yes             | no
                                                 v                 v
                                          FromVaultFile     secrets.dat?
                                                            | yes        | no
                                                            v            v
                                                     FromLegacyFile  FromKeychain
```

Each `From*` state becomes `Vault` at the first sign-in in the OpenAlgo
Desktop window that succeeds. A sign-in from anywhere else (a browser or a
program on this computer, another device, a tunnel) moves nothing and reads
no keychain: it gets one fixed answer, "Sign in once in the OpenAlgo Desktop
window...", whatever name and password it sent.

1. **Read the old keys.** `FromVaultFile`: check `vault.json` (then
   `vault.next.json`, a password change an older build left half done)
   without a password, then open them with the typed password.
   `FromLegacyFile`: decode `secrets.dat`. `FromKeychain`: read `data-key`
   and `api-key-pepper` from the keychain: the one last prompt. It is read
   at every such sign-in in the window whatever name was typed, so whether
   the prompt appears tells nothing about the name.
2. **Prove them.** Keys from `secrets.dat` or the keychain must open the
   first encrypted row (the TOTP secret, else the API key, else broker
   keys, else a broker session) before any password is looked at: keys that
   open no row are another install's (see failures), the same for every
   name and password. Then the stored password hash must verify with the
   pepper. A wrong password installs nothing.
3. **Copy into the database.** One `BEGIN IMMEDIATE` transaction inserts the
   vault row (wrapped with the typed password; `source` says where from;
   for the keychain `keychain_cleanup = 'pending'`), reads it back inside
   the transaction and unwraps and decrypts the witness again, then commits
   with `synchronous = FULL` so the commit is on disk before step 5.
4. **Verify after the commit.** A new connection reads the row, unwraps it
   and decrypts the witness.
5. **Delete the source.** `vault.json` and `vault.next.json`, or
   `secrets.dat` (after the AAD re-encryption it carries), are removed and
   the folder synced. Keychain entries are deleted once and
   `keychain_cleanup` becomes `done`; if the keychain refuses, `failed`, and
   it is never touched again (the troubleshooting page says how to remove
   them by hand).

Crash at every step:

| Stopped after | Left behind | Next sign-in |
| --- | --- | --- |
| 1 or 2 | the old source, no row | starts over from step 1 |
| 3 before COMMIT | the old source, no row (rolled back) | starts over from step 1 |
| 3 (committed) or 4 | row and old source | `Vault`: unwraps the row; the cleanup of step 5 runs then. The keychain is not read. |
| 5, keychain deletion not reached | row with `pending` | `Vault`; the deletion is attempted once, then `done` or `failed` |
| 5 done | row | `Vault` |

The source is never deleted before the row is committed, on disk and
verified. The keychain is never read once a row exists.

## Failures

| Situation | What the trader sees | Choices |
| --- | --- | --- |
| Keychain locked or access refused (`FromKeychain`) | "OpenAlgo needs to read your keys from the system keychain one last time to move them into its own database, and the keychain refused or is locked." | **Allow the keychain once and retry** (signs in again with what was typed; choose Allow when the system asks). **Start fresh**. |
| Keychain has no entries, or entries that open no row (a folder from another computer, a reset) | "The keys for this account are not in this computer's keychain." | **Start fresh** (or restore the folder on the computer it came from). |
| Wrong password | "Invalid credentials", as before | - |
| Any of these, from anywhere but the OpenAlgo Desktop window | "Invalid credentials" (the fixed "Sign in once in the OpenAlgo Desktop window" while keys still have to move): the same for every name and password | Sign in in the desktop window |
| Damaged vault row or unreadable `vault.json` | "OpenAlgo could not read the keys saved with your account." | **Start fresh** |
| A write fails during a move | The sign-in fails with "try again"; the source is untouched | retry |
| Forgotten password | Forgot password page | **Set a new password** (same operation as Start fresh) or Reset account |

**Start fresh** and **Set a new password** are one operation
(`AuthService::start_fresh`), allowed only from the OpenAlgo Desktop window
on this computer after a native confirmation (a Tauri command, like Reset
account), never over HTTP: nothing reaching the server over the network can
replace the password. In one transaction: new random keys; the vault
wrapped with the new password (`source = fresh`; `keychain_cleanup =
abandoned` when the keychain was unreadable, so it is never touched); the
new password hash; a new API key (the order mode is kept); a new TOTP
secret with every "require the authenticator" switch off; and every
encrypted value dropped (`key_vault::drop_encrypted_values`): saved broker
keys (the broker id, client id and redirect URL stay), stored broker
sessions, pending broker sign-ins, the Telegram bot token and linked users'
saved keys, the Slack and Discord tokens of the Agent's chat apps, the
WhatsApp pairing. Kept: the account (name and email),
settings, strategies, webhook and Chartink addresses, AI client tokens,
watchlists, logs, history and sandbox mode, none of which is encrypted.
Every browser session ends and every cache is cleared. Then the new vault
is unwrapped and the new TOTP secret decrypted (verification), and old
`vault.json`, `vault.next.json` and `secrets.dat` are deleted.

The TOTP reset of the web cannot work here: the TOTP secret is encrypted
with the data key, which is locked while nobody is signed in. The
`/auth/reset-password` route is retired with the web page it served.

## What a sign-in tells (security review)

A background review of the first Phase B push found that a sign-in could
tell a right password from a wrong one. Every failure is now built so that
it cannot:

- **The app window.** The local server cannot tell the OpenAlgo Desktop
  window from a browser tab or a program on the same computer: all are
  loopback, with the same host and origin. Each start makes a random proof
  (`security::window`); the shell command `window_proof` gives it to the
  main window on the app's own page only, and its sign-in page sends it in
  the `X-OpenAlgo-Window` header. `middleware::sign_in_from` accepts it
  only from this computer.
- **One answer for everyone else.** `Opened::Unreadable` (keys that cannot
  be read, whatever was typed) and `Opened::FailedAfterProof` (the password
  was proven, then a write or a check failed) reach the app window with the
  ways out. Anyone else gets the 401 "Invalid credentials" a wrong password
  gets, spending the same budget; while keys still have to move, the one
  fixed `SIGN_IN_IN_APP_WINDOW_FIRST`.
- **No answer depends on what was typed before the proof.** `key_state`
  reads the account's hash, the vault row (checked without a password by
  `key_vault::check`), the vault files, `secrets.dat` or the keychain, and
  proves earlier keys on the data, before it looks at the name or the
  password. So a damaged vault, a locked keychain or another install's keys
  answer the same for every name and password, also in the app window.
  Recovery choices that need the password (a move that failed after the
  proof) appear only for the right password. The keychain-unreadable and
  damaged-vault choices cannot wait for a proof (the pepper the hash needs
  is in the keychain or the vault), so the app window gets them for any
  input; they say nothing about the input.
- **The same work on every path.** `hashing::pad_argon2_runs` ends every
  sign-in with stand-in Argon2 runs up to `SIGN_IN_ARGON2_RUNS` (two: open
  the vault, check the hash; two per vault file in that state), so no early
  return before Argon2 shows in the timing.
- **No system text in answers or in the error log.** Answers carry fixed
  sentences (`AppError::client_message`). WARN and ERROR lines land in the
  error log the Diagnostics page serves, so what the keychain says (its item
  names, file paths, the system's own text) is logged at INFO only.
- **Key material never prints.** Keychain reads come back as `Secret`
  (redacted, zeroed); the peppered password and a vault file's bytes are
  zeroed after use.

## Caches against the web

The web's rules (`database/auth_db.py` lines 160-175, `invalidate_user_cache`
and `invalidate_user_auth_cache`, `utils/thread_safe_cache.py`) and the
desktop after this change. `crate::cache::TtlCache` is the Rust
`LockedTTLCache`: maxsize, TTL, `generation`, `fill`, `invalidate`,
`clear`, `get_or_load`.

| Cache | Web | Desktop | Holds | Cleared by | Race guard | Difference, if any |
| --- | --- | --- | --- | --- | --- | --- |
| Verified API keys | 1024, 10 h, user id | `ApiKeyCache.verified`: 1024, 10 h, the account name | HMAC of the presented key under a per-process key -> account name | regeneration, logout (lock), password change or reset, start fresh, account reset, broker sign-in or switch (`persist`, `revoke_held`) | generations read before the query; `fill` drops a stale answer | Keyed by a per-process HMAC, not the key: stronger than the web's key-as-key. |
| Invalid API keys | 512, 5 min | `ApiKeyCache.invalid`: 512, 5 min | HMAC -> nothing | same | same | - |
| Order mode | 128, 60 s, invalidated on change | `ApiKeyCache.order_mode`: 128, 60 s | `auto` / `semi_auto` | `set_order_mode` after its write; every clear above | generation read before the query | Was read from the database on every order; now cached as on the web. |
| Broker auth and feed tokens | 1024 each, TTL until the next 03:00 IST (5 min to 24 h) | `AppState.broker_session`: one slot | the decrypted session (`Secret`) | logout, switch, boundary, account reset, start fresh | `try_resume` re-reads the stored row under `session_lock` before installing; the boundary clears only the session it read (compare and clear) | Exact boundary instead of a clamped TTL: no 5-minute tail after 03:00. One slot because one broker is logged in at a time. |
| Broker name | 1024, 50 min | `ServerConfig.active_broker` in memory | the active broker id | reloaded after every write | writers reload after their commit | A settings snapshot, not a TTL cache. |
| Symbol master | loaded at login, cleared at logout | `SymbolResolver`: one generation, bounded by the master | broker symbols and tokens (no secret) | broker session end (logout, switch, boundary) | a load is accepted only if no `clear` ran since the loader read the clear generation (`load_master_if`) | - |
| Instrument facts (`/charts`) | - | `FactsCache`: 256, 60 s, tagged with the master generation | facts from the master and the calendar | logout; any master change makes entries miss | `TtlCache` generation; entries from an older master are ignored | Desktop only. |
| Chart sync compressed replies | `chart_sync_service._gzip_cache`: 8, 600 s | `trading::chart_sync::Caches.gzip`: 8, 600 s | (account, ETag) -> the gzip of a state reply already searched for every credential | logout and every other clear of `AuthService::clear_caches` | `TtlCache` generation read before the compression; one filled across a clear is not kept | Also cleared at logout (the web keeps it). |
| Chart module hashes | `chart_sync_modules._HASH_CACHE`: 512, 1 day | `Caches.module_hashes`: 512, 1 day | (path, size, modification and change times) -> the file's SHA-256 and size; kept only when the read length is the measured size | as above; an entry whose bytes no read returns is dropped (`forget_hash`) | same | Change time is the creation time on Windows. |
| Chart module credential checks | `chart_sync_modules._CHECK_CACHE`: 512, 1 day | `Caches.module_checks`: 512, 1 day | (file SHA-256, first 16 hex of the SHA-256 of the sorted credential values) -> clean, or the position of the first match: never a value or a kind | as above; dropped when serving finds a credential the entry called clean | same | - |
| Quotes | per-symbol in the feed proxy | feed bridge `last_tick`, held instruments only; adapter snapshots live with their socket | ticks | broker session end (`bridge.reset`, socket teardown) | filled only for held instruments from the live socket | The bridge's subscription bookkeeping (`applied`) can be re-inserted after a reset by a subscribe in flight; recorded for the feed work (it holds no quote or credential). |
| Capability store (frontend) | per page | `brokerStore` capabilities | what the logged-in broker supports | a session change pushed by the server (`active_sessions_update`), logout | a reply for an earlier broker is ignored (STATE-01) | - |
| Browser sessions | Flask session | `WebSessionStore`: 256, anonymous 30 min idle, pending TOTP 5 min | session id -> user, CSRF token, pending sign-in (with staged keys) | logout, password change or reset, start fresh, account reset, boundary; a pending sign-in older than 5 minutes loses its staged keys at the next 30-second session poll (`drop_stale_sign_ins`), whether or not its browser comes back | the logout clears them under the lock a sign-in issues its session under | - |
| Sign-in failure reasons | none: `/broker?error=<code>` maps a fixed code to a fixed sentence on the page | `WebSessionStore.sign_in_failures`: 64, 10 min | random id (the only thing in the address) -> broker, the trader sentence, the browser session it came back with | logout and every other clear of the browser sessions; each reason is read once, only by its own session (one that came without a cookie, an XTS post-back, by any signed-in session) | `fill` through the generation read just before; a logout in between stores nothing | Desktop only: the broker's own sentence stays server-side, so Select Broker never shows text from its address (`session::sign_in_failures`). |
| Alert channel settings | `services/alerts/settings.py`: 16, 300 s, cleared by the write | `messaging::channels::settings`: 16, 300 s | each channel's switch and event groups (no secret; the webhook URL is never cached) | the write that changed it, after its commit; logout and every other clear of `AuthService::clear_caches` | `TtlCache` generation read before the query; a read overtaken by a write is answered but not kept (`a_read_overtaken_by_a_write_is_not_cached`) | Also cleared at logout (the web keeps it). |
| XTS market-data session | the token an "Invalid Token" refresh got lives one request (`BrokerData.feed_token`); 5paisa XTS's feed reads the stored token at every reconnect (web #2484) | `families::xts::session::MarketSessions`: 1, until 03:00 IST | the renewed market-data token (`Secret`) and its user id | every sign-in, resume and sign-out of the adapter (`remember_market_keys`; `on_logout` runs at a logout, a broker switch and the daily boundary) | generation read before the renewal's login; a renewal overtaken by a sign-out answers its own call and is not kept (`a_renewal_across_a_sign_out_is_not_kept`) | Kept across calls, so later quotes, history and 5paisa XTS's feed share one session instead of logging in again. |
| TradeSmart index names | `broker/tradesmart/api/data.py` `_index_tsym_cache`: 64, 24 h | `NorenBroker::index_eod_names` (`data::index_eod_name`): 64, 24 h | (exchange, token) -> the index name `/GetSecurityInfo` reports, which daily history asks `/EODChartData` with (no account data) | `on_logout` of every adapter: logout (at the lock), a broker switch and the daily boundary (`BrokerRuntime::teardown`) | `TtlCache` generation read before the lookup; a name answered after the session ended is returned but not kept (`brokers::tradesmart::tests::an_index_name_answered_after_the_session_ended_is_not_kept`) | Also cleared when the session ends (the web keeps it for its TTL); a failed lookup is not kept, as on the web. |
| Zerodha cancelled GTTs | `broker/zerodha/api/gtt_api.py` `_CANCELLED`: 512, 18 h | `zerodha::gtt::CancelledGtts`: 512, 18 h | trigger id -> Kite's GTT as read back after a cancel through OpenAlgo, listed by the history GTT book (web #2511) | `on_logout` of every adapter: logout (at the lock), a broker switch and the daily boundary | `TtlCache` generation read before the cancel is sent; a read-back answering after the session ended is not kept (`brokers::zerodha::tests::gtt_book::a_cancel_read_back_after_the_session_ended_is_not_kept`) | Also cleared when the session ends (the web keeps it until it restarts), so a GTT cancelled before a logout leaves the history book until it is cancelled again. |
| Broker adapter state | module globals per broker | per adapter | e.g. XTS market keys, OTP tokens, funds; Kotak's Holdings costs of carried positions (`TtlCache`, 8 sessions, 5 min, as the web's); Tradejini's order symbols (`TtlCache`, 4096 orders, 12 h: order id -> the OpenAlgo symbol its order book row gives, for order updates that name only the trading symbol) | `on_logout` of every adapter at the lock, not only the active one | Kotak's costs and Tradejini's order symbols: `TtlCache` generation, a holdings or order book read answering after a logout is not kept (Tradejini: `a_logout_during_the_book_read_keeps_nothing_of_it`) | Symbol-to-id lookups of a few adapters (Arrow, HDFC Sky, IndMoney, Samco, Motilal traits) stay: bounded, no account data. |
| Nubra open interest | `broker/nubra/api/market_data_v2.py` `_open_interest`: 20,000, 30 s | `NubraBroker::open_interest` (`market_data_v2::open_interest_cache`): 20,000, 30 s | Nubra's instrument number -> the open interest last read (market data, no account data) | `on_logout` of every adapter: logout (at the lock), a broker switch and the daily boundary | `TtlCache` generation read before the request; a reading that answers after the session ended is returned but not kept (`tests/it/brokers_direct_batch_b/nubra_v2/quotes.rs` `a_reading_that_crosses_a_logout_is_not_kept`) | Also cleared when the session ends (the web keeps it for its TTL). A read that failed is not kept, as on the web. |
| ChatGPT plan's model list | `services/agent/chatgpt_models.py`: one list, 5 min, 1 min after a failure | `agent::chatgpt::models::PlanModelLists`: 4, 5 min, 1 min after a failure | SHA-256 of the access token -> the model names OpenAI lists for the plan, or the sentence for why it did not (no token, no account) | a sign-in, an import, a disconnect; the plan's stop at a logout | `TtlCache` generation read before the request; a list read across a disconnect answers its caller and is not kept (`agent::chatgpt::tests::models::a_list_read_across_a_disconnect_is_not_kept`) | - |
| Agent connectors | none: `services/agent/mcp/registry.py` reads the rows each time | `agent::mcp::ExternalData.saved`: 1, 10 min | the connectors as last read: names, addresses, header names, switches, what their last test listed and what each tool may do (never a header value) | every write to a connector, after its commit; logout and every other clear of `AuthService::clear_caches` (a fresh start and an account reset take the header values) | `TtlCache` generation read before the query; a read overtaken by a write is answered but not kept (`agent::mcp::tests::connectors::a_read_overtaken_by_a_write_is_not_kept`) | A turn is built on the runtime, which may not wait for the database. Rows that cannot be read are not kept, and switch every connector off for that turn. |
| A view's reads of a connector | `services/agent/view_reads.py`: 60 s, per trader, bot and request | `agent::mcp::ExternalData.views` (`agent::mcp::view_reads`): 32, 60 s, and a failure for as long as the connector's client keeps its own (30 s) | (chat, connector as saved, tool, arguments) -> what the connector answered, at most 400,000 characters, or why it did not (no account data: a view sends a connector the trader's own words only) | every write to a connector, after its commit; logout and every other clear of `AuthService::clear_caches` | `TtlCache` generation read before the request; an answer that crosses a lock goes to the view that asked and is not kept (`agent::mcp::tests::views::nothing_a_view_was_answered_outlives_a_lock`) | A kept answer is given only after the tool and its arguments were checked again. |
| Media addresses a connector named | `services/agent/media_links.py`: 512 chats, 64 each, 24 h | `agent::media::links::Links`: 64 chats, 64 each, 24 h | chat -> the addresses of images, videos and sound that connectors' answers in it named, with what each shows (they can carry a signature, so they are never logged or stored) | logout and every other clear of `AuthService::clear_caches`; the deletion of the chat | a generation read before the connector is asked; an answer from before a clear names nothing (`agent::mcp::tests::media::an_answer_from_before_a_sign_out_names_nothing`) | No `TtlCache`: the oldest of a chat goes first. |
| What a chat was told of its bot's notes and skills | `services/agent/turn_context.py`: 2,048, 1 h from the chat's last question | `agent::bots::kept::Chats`: 128, 1 h from the chat's last question | (trader, bot, chat and when it was made) -> the lines of the bot's notes and learned skills the chat's last answer was told (as stored, keys masked) | logout and every other clear of `AuthService::clear_caches` | `TtlCache` generation read before the database; lines read across a clear answer their question and are not kept (`agent::bots::kept::tests::lines_read_across_a_clear_are_not_kept`) | Every answer reads the database all the same and goes on with the held lines only while each still stands there and what is new is the bot's own, so what is deleted, forgotten, replaced or switched off is gone at once without a writer telling the cache. The web holds them whatever the bot did, and holds the bot's name, which only the trader changes here. |
| Calls of a connector's page that wait for the trader | `services/agent/mcp_app_approvals.py`: 256, 600 s | `agent::apps::approvals::Approvals`: 256, 600 s | a random id -> the fingerprint of one call: the user, the sign-in, the chat, the page, the connector as saved, the tool as described and the arguments (never the arguments themselves) | its answer, whatever it is; logout, a lock, a fresh start and an account reset (`AgentModule::stop_all`) | none to lose: an id is taken once under the lock, and the sign-in is part of the call, so one opened while the trader signed out fits no later answer (`server::tests::agent_apps::an_approval_runs_nothing_but_the_call_it_was_opened_for`) | No `TtlCache`: the oldest goes first. |
| Agent charts' previous closes | `services/agent/tools/price_reference.py`: 512, 6 h | `agent::tools::price_reference::PreviousCloses`: 512, 6 h | (broker, symbol, exchange, session, `api` or `db`) -> the close of the session before (market data, no account data) | logout, a broker switch and every other clear of `AuthService::clear_caches` | `TtlCache` generation read before the history request; a close read across a clear answers its chart and is not kept (`agent::tools::price_reference::tests::a_close_read_across_a_clear_is_not_kept`) | Also cleared at logout (the web keeps it for its TTL). A close that could not be read is not kept, as on the web. |
| Device sign-in settings | `utils/device_auth/settings.py`: 1, 30 s, cleared by the save | `DeviceAuth.settings`: 1, 30 s | the two switches, who saved and when (no secret) | the save that changed it, after its commit; logout and every other clear of `AuthService::clear_caches` | `TtlCache` generation read before the query; a table that cannot be read answers "off" and is never cached (`device_auth::settings::tests::an_unreadable_table_is_off_and_never_cached`) | Also cleared at logout. |
| Signed-in devices | `services/device_auth_service.py` `grant_cache`: 2048, 30 s | `DeviceAuth.grants`: 2048, 30 s | device public id -> the device as last read (`None`: signed out); no token or digest | every sign-out and narrowing refresh after its commit (`invalidate`); "Sign out all devices", a password change, a fresh start and an account reset clear it; `AuthService::clear_caches` | generation read before the query (`device_auth::service::tests::races::a_sign_out_during_the_cache_fill`); a read that failed is never cached (design revision M3) | A failed read is an error, never "signed out" (the web's cache could store `None` from a failure). |
| How watched orders ended | `services/agent/order_watches.py` `_remembered`: 500, no expiry | `agent::watches::orders::Orders::endings`: 500, no expiry | (order number, sandbox or a hash of the broker account) -> how it ended, in OpenAlgo's words and a masked reason (no key, no account number) | the last sign-out | a watch is stored before it looks here, and an ending is remembered before the watches are read, so one of the two sees the other (`agent::chat::tests::watches::an_order_that_ends_while_its_watch_is_being_set_is_caught`); a book read while the account changed is dropped | Told apart by account; the web goes by trader and number. |
| Market calendar windows | `database/market_calendar_db.py` `_session_windows`: 1000, 60 s, cleared by `clear_market_calendar_cache` (openalgo#2774) | `AppState::session_windows`: 1000, 60 s | (date, exchange) -> that day's session window (no account data), which the option tools read the MCX and NCO expiry cut-off from | a holiday added or deleted and a timing changed, after the write (`market_calendar_service`) | `TtlCache` generation read before the query; a window read across an edit is answered but not kept (`services::market_calendar_service::session_tests::an_edit_during_the_read_is_not_kept`) | A shut day is not kept: the desktop's read answers a shut day and a failed read alike, and a failure must never be kept. |
| Device last use | `_touched`: 4096, 300 s | `DeviceAuth.touched`: 4096, 300 s | device public id -> when its last use was last written | `AuthService::clear_caches` | none needed: only throttles a write | - |
| Device signing key | `utils/device_auth/tokens.py` key cache, by kid, path and mtime | `DeviceAuth.signing`: one slot | the Ed25519 key, opened with the data key | logout (the lock) and every other clear of `AuthService::clear_caches`; replaced by "Also replace the signing key" | loaded only while unlocked; a token checked while locked is "locked", never a bad signature (`device_auth::tokens::tests::a_token_checked_while_locked_is_locked_not_a_bad_signature`) | Encrypted in the database, never a file (KEY-01). |
| Security thresholds | `database/settings_db.py` `_settings_cache` (`security_settings`), invalidated by the save | `Monitor.settings` (`services::monitor`): 1, 1 h | the auto-ban switch and thresholds (no secret) | `security_service::save_settings` after its commit | `TtlCache` generation read before the query; a read overtaken by a save is answered, not kept; a read that fails answers the defaults for that call only and is never cached (web cache eval `guard.fills-through-a-generation`: `services::monitor::tests::thresholds_read_before_a_save_are_not_kept`) | The web cached the defaults after a failed read. |
| Banned addresses | `database/traffic_db.py` `_ip_ban_cache`: 2048 addresses, 60 s, filled through its generation | `Monitor.bans`: the whole ban list, bounded by the ban table's cap | address -> expiry | reloaded after every ban, unban and automatic ban (`reload_bans`) | reloads take turns (`ban_reload`), each storing what it read under its turn, so one that read before a ban never stores over one that read after (web cache eval `stale-fill.ip-ban`: `services::monitor::tests::a_ban_survives_a_racing_reload`) | The whole list in memory, reloaded after each change, instead of a per-address answer with a TTL. |
| Fyers funds | `broker/fyers/api/funds.py` `_cache`: 1 session, 60 s | `fyers::funds::FundsCache`: 1 session, 60 s, with its 429 backoff | the funds of the session's token (keyed by its SHA-256) | every order call through the adapter (place, modify, cancel, cancel all, close all), whatever its outcome; `on_logout` | a generation read before the funds request; a read overtaken by an order call is answered, not kept (`brokers::fyers::funds::tests::a_read_from_before_an_order_is_not_kept`) | The web clears it on no order, so funds read right after a fill were the funds from before it (openalgo#2275, web cache eval `fyers-funds-invalidated-by-orders`). |
| CoinDCX market snapshots | `broker/coindcx/api/data.py` `_snapshots`: 4, 1 s; `_option_tickers`: 1024, 5 s | `coindcx::data::Market`: snapshots 4, 1 s; option tickers 1024, 5 s | a product's public ticker and book snapshot; an option's public ticker (no account data) | expiry only, as the web's | `TtlCache` generation read before the request | - |
| One-time codes of the chat apps | `services/agent/channels.py`: 10 min | `agent::chat_apps::codes::Codes`: one code for each app and trader, 10 min; 1,000 accounts that guessed, 5 min | the SHA-256 digest of a code, its trader, the app's bot and the browser session it was made in (never the code) | the code that pairs, one sent where others read it, a new one, the last sign-out | taken and removed in one hold of its lock | On the web a code outlives the sign-out. |
| Requests sent to a chat app | `services/agent/channel_approvals.py`: 64, 24 h | `agent::chat_apps::held::Cards`: 64, 24 h; the oldest goes first | random token -> the paused answer, the call, and the account, pairing and session it was sent to (no order details) | an answer to it, unpairing, pausing, a switch, a change of bot or phone, the last sign-out | the claim of the paused answer reads the pairing again in its own transaction | On the web a request outlives a pause and a new pairing. |
| Questions sent to a chat app | `services/agent/channel_approvals.py`: one an app, 30 min | `agent::chat_apps::questions`: ten an app, 30 min; the oldest goes first | the Inbox item, its bot, and the account, pairing and session it was sent to | the next message, as a request | the item is answered by the Inbox's one claim | - |
| Texts OpenAlgo sent to the trader's own WhatsApp chat | none | `messaging::whatsapp::sent::SentTexts`: 256, 10 min | the digest of a text OpenAlgo sent, so that its copy is not read as the trader's | expiry, a phone unlinked | noted before it is sent | Desktop only. |
| Slack and Discord events that were read | `services/agent/chat_app_socket.py`: 512 | `agent::chat_apps::connect`: 512 a connection; Slack's last 100 in the database as well | event ids (no text, no account) | the end of the connection; those in the database with the tokens | noted before the event is acted on | Slack's are kept over a restart. |

Not caches in this sense, unchanged: rate limiter and sign-in backoff
windows (bounded, per source and per account), MCP and webhook rate
windows, the analyzer mode memo (written under the reader's lock), and the
authenticator time steps already accepted (`security::totp::UsedSteps`,
one per account, in memory only: a restart within the code's 90 seconds
forgets them).

## Tests (acceptance)

| Acceptance item | Test |
| --- | --- |
| New install: password mode, zero keychain calls, vault in openalgo.db | `security::tests::a_new_install_never_touches_the_keychain` |
| Keychain move: copied, verified, entries deleted, rows readable, never read again | `server::tests::key_vault::keychain_keys_move_once_and_the_keychain_is_never_read_again` |
| A stop at every step recovers | `server::tests::key_vault::a_stop_at_every_step_of_the_move_recovers` |
| Unreadable keychain: retry and start fresh | `server::tests::key_vault::an_unreadable_keychain_offers_retry_and_start_fresh` |
| No caller but the app window can tell a right password from a wrong one | `server::tests::key_vault::nobody_but_the_app_window_can_tell_a_right_password_from_a_wrong_one`, `server::tests::key_vault::the_ways_out_need_the_password_and_the_app_window` |
| Every sign-in costs the same work | `security::tests::every_sign_in_costs_the_same_work_whatever_it_finds` |
| No system text in answers or the error log; no key prints | `server::tests::key_vault::the_error_log_never_carries_what_the_keychain_said`, `error::tests::key_and_os_errors_never_reach_an_answer`, `security::keystore::tests::a_keychain_read_never_prints_the_key`, `security::window::tests::a_proof_matches_itself_only_and_never_prints` |
| `vault.json` move | `server::tests::key_vault::a_password_mode_vault_file_moves_into_the_database_once` |
| Locked before sign-in and after logout | `server::tests::key_vault::locked_before_sign_in_and_after_logout_every_surface_refuses` |
| Quitting wipes the keys | `server::tests::key_vault::quitting_wipes_the_keys` |
| Password change: one transaction, fault test | `server::tests::key_vault::a_password_change_writes_hash_and_vault_together` |
| Forgotten password | `server::tests::key_vault::a_new_password_without_the_old_one_drops_only_encrypted_values` |
| Caches | `services::apikey_service::tests::*`, `cache::tests::*`, `session::sign_in_failures::tests::*`, master and facts race tests |
| The OS keychain is never written | `security::keystore::tests::the_os_keychain_is_never_written` (`KeyringStore` has no write code) |
| macOS, Windows and Linux | CI on four systems: the full suite, then the step "KEY-01 keys without the OS keychain, on this system" in `rust-test`, which runs the tests above by name and lists each one (nextest profile `key01`) |

## Tests and the harness

The in-memory keystore of the test harness and the dev server
(`MemoryKeyStore`, `KeyStore::harness_keys`) opens the app unlocked with keys
it keeps, as the keychain mode of earlier builds did, so the many feature
tests need no sign-in. Account setup wraps those keys into the vault, so a
reopened harness app still opens what it wrote. The KEY-01 tests use
`CountingKeyStore`, which behaves like the OS keychain and counts every
call; production uses the OS keychain (`KeyringStore`) for the one-time move
only.

