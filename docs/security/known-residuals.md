# Known security residuals

Risks that are reduced but not closed, with what bounds them. Each entry
names the code that carries the defence.

## Broker sign-in: forged callbacks (login CSRF)

Every way a broker session is created or replaced, and what protects it
(`services/broker_auth_service.rs`, `db/sqlite/oauth_state.rs`,
`server/routes/broker.rs`, `server/middleware.rs`). The table-driven test
`server::tests::every_way_to_create_a_broker_session_refuses_a_forged_attempt`
tries each one the way a forger would.

| Entry point | Protection |
| --- | --- |
| `GET /<broker>/callback` with `state` | Single-use `state` (only its hash stored), matched to the broker, 10-minute expiry |
| `GET /<broker>/callback` without `state` (dhan, shoonya, zebu, tradesmart, flattrade, arrow, hdfcsky, hdfcsecurities, aliceblue, rupeezy, nuvama) | Only the newest pending sign-in of that broker started by the same browser session, within 3 minutes, once; all other pending rows of that broker and session dropped with it. Dhan: a repeated `consentAppId` must be the one this sign-in created |
| `POST /<broker>/callback` (compositedge `session=`) | Public and CSRF-exempt, so it needs the single-use `state` on its query; without a valid one it is refused |
| `POST /auth/broker/oauth/manual` (pasted address, tradesmart pasted token) | Signed-in user, CSRF token and same-origin check, and a pending sign-in for that broker started by the same browser session (by its `state`, else the newest one) |
| `POST /<broker>/callback` (in-app login form, TOTP brokers) | Signed-in user, CSRF token and same-origin check |
| `POST /<broker>/callback` with no fields (saved-key brokers: fivepaisaxts, ibulls, iifl, jainamxts, rmoney, wisdom, coindcx, deltaexchange, sahi, dhan_sandbox) | As the login form: signed-in user, CSRF token and same-origin check. The web signs these in on a `GET` of the callback; here that `GET` returns to the broker page and signs in nothing |
| `GET /<broker>/callback` without a query (definedge, nubra: the login OTP is texted as the page opens) | Signed-in user, a same-origin navigation only (`Sec-Fetch-Site` `same-origin` or `none`, else the app's own `Origin` or `Referer`), and the login limit. A cross-site open sends nothing, keeps a pending OTP and uses no login attempt; the page then offers Send OTP, the CSRF-checked `POST` above |
| `GET /<broker>/initiate-oauth`, and `GET /<broker>/callback` without a query (redirect brokers; the web's first visit) | Creates no session; records a pending sign-in (what a state-less callback completes) only for the signed-in user on a same-origin navigation (`Sec-Fetch-Site` `same-origin` or `none`, else the app's own `Origin` or `Referer`; the app sends `Referrer-Policy: same-origin`). Any other open, another site's included, goes to the broker page and changes nothing: no pending row, none used up |
| Session resume after restart | Only the encrypted stored session of this install, checked with the broker |

On every path, before anything is stored, the account the broker returns
must be the configured one (`catalog::configured_account`: the client id or
the `client_id:::key` prefix, for Dhan and the Noren family; the client id
entered on Broker Configuration for Arrow, HDFC Sky, HDFC Securities,
AliceBlue, Rupeezy and Nuvama (its login answer's `eqAccID`, else `coAccID`)), else the account of the last session with that broker. A
mismatch is refused and the live session and its stored row are left as they
were. That account is the one the broker itself names for the session
(marketcalls/openalgo#2337): Dhan's consent answer or its fund limits for a
pasted token, never the client id saved here, and a token whose account Dhan
does not name is refused. A CompositEdge session whose account is not the
market data keys' account is refused too, and so is an RMoney sign-in whose
Market Data keys belong to another account than its Interactive keys. Saving a broker's settings again forgets an ended session's account,
which is how a trader switches accounts. A state-less callback with no known
account is refused.

Residual: these brokers' redirects do not reliably echo `state`, and the
session cookie is `SameSite=Lax`, so a cross-site top-level GET to the
callback carries it. While the trader has a sign-in pending (3 minutes), a
page could try to complete it with a code for another account; the account
binding refuses that. What remains is a forged callback for the trader's
own account, which gains the forger nothing. Dhan's redirect normally
carries only `tokenId` and its consume call returns no consent id, so there
the account binding (and the trader's own app secret, without which a
`tokenId` cannot be consumed) does the verification. OpenAlgo web has the
same exposure for these brokers: its callbacks do not check `state`.

## The built-in ngrok tunnel: what is reachable

The tunnel (`services::tunnel`, ngrok's SDK in process) runs only while the
trader is signed in: it opens at the sign-in when **Enable Ngrok Tunnel** is
on and closes at the sign-out, a fresh start, an account reset and quitting.
Its connections are served by the app's own router with every layer
(`server::tunnel`), and each request is marked as coming through it before
any layer runs, so it is a tunnel caller (`Source::Tunnel`) whatever its
headers say: one shared identity, never this computer, matching no IP
allowlist, never banned, with the tunnel's own sign-in and failure budgets.
Only these paths are served through it, by exact shape
(`server::tunnel::reach`); everything else answers a 404 notice before the
router runs:

| Path | Credential | Notes |
| --- | --- | --- |
| `/api/v1/*` | API key in the body | The web's limits; behind the tunnel a valid key gets its own window |
| `POST /strategy/webhook/{token}` | The secret address | An IP allowlist with entries refuses tunnel callers |
| `POST /chartink/webhook/{webhook_id}` | The secret address | |
| `POST /flow/webhook/{token}`, `POST /flow/webhook/{token}/{symbol}` | The token address plus the workflow's secret (in the body, or `?secret=` for URL auth) | 100 a minute per workflow; ten wrong secrets in 10 minutes lock that workflow's webhook for 15 minutes; `/flow/api/*` and the Flow pages are not reachable |
| `POST /agent/webhook/{token}` | The secret address | Starts an automation of the Agent, whose every order waits for the trader. Ten a minute and thirty runs an hour for each automation, whoever calls; a paused or replaced address answers as an unknown one |
| `/mcp`, `/mcp/healthz` | MCP bearer token | Not there at all unless Remote MCP is on |
| `GET /chart-sync/api/state`, `GET /chart-sync/api/modules/{sha256}`, `GET /chart-sync/api/instrument`, `GET /watchlist/api/device/lists` | A device's access token with Charts (`read:charts`) | GET only: chart sync's save (a `PUT` on the same path) and its summary stay on this computer. A session cookie alone is refused through any tunnel (401 `invalid_request`), so only a device reads there; its window is its grant's. Residual: a stranger with the address can send invented tokens; each is refused without a database read and counted on the tunnel's failure budget, which a valid token never meets |
| `/{broker}/callback` (catalogue brokers) | none here | Answered with a 307 to the same path and query on `http://127.0.0.1:<port>`, where the browser session that started the sign-in is; nothing is processed through the tunnel |

Not reachable through it: the app's pages and static files, `/auth/*`
(sign-in, sign-out, CSRF token), `/setup`, Socket.IO, every session route,
the OpenScript runner host and anything with an empty, `.` or `..` path
segment. So nobody can sign in through the built-in tunnel. A tunnel the
trader runs (cloudflared, an ngrok agent) is unchanged: callers through it
are tunnel callers by their headers and `Host`, and the sign-in page is
reachable there as before.

The authtoken is sealed with the data key in `settings.ngrok_authtoken`
(bound to its row and column), opened only while signed in, never returned
by `/api/tunnel`, and listed in `key_vault::drop_encrypted_values` and
`key_vault::witness`. ngrok's answer to a malformed token repeats it; that
answer is never logged (only its error code), and other answers are logged
with the token removed (`ngrok_sdk::redacted`). The SDK verifies ngrok's own
CA bundled in the crate, over rustls with ring.

Every connection through it is bounded (`server::tunnel::Limits`, security
review of the tunnel): 10 s to send the request's headers (an idle
connection is closed then), 10 s for its body, one request per connection
(no keep-alive), and 90 s for the connection's whole life. The app's answer
is waited for 60 s, the slowest legitimate call (an order: up to 10 s for
the broker pacer and the broker request's 30 s timeout); past it the caller
is told the request is still being worked on, and the work runs on in a
task the app owns, so an order is never cut off half-way. That detached
work is bounded too: each request's work holds one of 128 permits
(`services::tunnel::MAX_WORK`, for the app's whole life) until it has
actually ended, and a request that finds none free is answered 503 at once,
before anything of it runs. At most 128 connections are served at once;
the next caller is turned away at once (its connection closed), never
queued.

Residual: a stranger who finds the tunnel address and keeps opening slow
connections can fill those 128 places; each is held at most 90 s, alerts
arriving meanwhile are turned away at once rather than left waiting, and
nothing else in the app is affected. ngrok's own limits on the free plan
apply in front of it.

The tunnel opens only on the saved domain (the free one ngrok gives every
account) and never on another address: an answer on any other address is
closed at once. With the switch on, the stored Host Server URL is
`https://<domain>` (`db::sqlite::tunnel::pin_host_server`), so the webhook
addresses, the Host check, the trusted origins and the automatic broker
redirect (`https://<domain>/<broker>/callback`, as a web user registers
it) are that one address whether the tunnel is online or not; nothing
follows the tunnel's live state. A sign-in that comes back through the
tunnel is sent on to this computer, as above.

## Credentials and limits behind a tunnel

Behind a tunnel or proxy on this computer every caller arrives from
loopback and cannot be told apart (`server::middleware::classify`), so they
share one identity. A low limit on that identity would let any stranger
who finds the tunnel address use it up and block the trader's own tunnel
callers, TradingView alerts included. So every surface that takes a random
credential (API keys, MCP tokens, feed keys, strategy webhook tokens,
Chartink webhook ids, Flow webhook tokens, the webhook tokens of automations,
device sign-in's access and refresh tokens) works in this order:

1. A resource guard on every request, this computer's included, 1000
   a second per caller (`Bucket::Guard`), far above legitimate use. Over
   it, a route that checks a credential still serves a valid one and
   refuses an invalid one (429); any other page is served only to a
   signed-in session.
2. This computer and devices on the network: the web's per-address limits
   (`/api/v1` 100 a second, 10 for orders; webhooks 100 a minute) before
   anything else. Nobody elsewhere can use them up.
3. The credential is checked first. It is cheap: an HMAC index lookup that
   misses for an invented API key (Argon2 only on an index hit, then
   cached), a digest lookup for MCP and strategy tokens, a locator lookup
   and a constant-time match for Chartink ids.
4. A valid credential is charged only to its own windows: behind a tunnel,
   its own copy of the per-address limit (`middleware::limiter_key`), plus
   the per-webhook windows. It is never refused because of other callers'
   traffic or failures.
5. An invalid one is charged to the caller's failure budget (ten a minute;
   one for this computer, one shared by every tunnel caller, one per
   network address; `middleware::failures_exhausted`). Once that is spent,
   the caller's further invalid attempts are refused at once, with no
   audit row, probe or log, while valid credentials still pass.

| Concern | What bounds it |
| --- | --- |
| Guessing | The credentials are random: API keys, MCP tokens, strategy webhook tokens and the webhook tokens of automations 256 bits, Chartink ids random UUIDs (122 bits). Guessing one is not feasible at any request rate; the failure budget bounds noise, not the odds |
| Load from invented credentials | Each costs one cheap lookup, and every request first passes the resource guard |
| Memory | The limiter table holds 8192 entries. Invented credentials get no entry (their failures count per caller); only valid credentials get a window of their own. A foreign IPv6 device is counted under its /64 (it can take any address in it), so rotating addresses takes one entry; devices in this machine's own prefix are counted one by one. When the table is full, request windows go first (oldest first; they hold no failures), and a failure count inside its window is never dropped. Only when every entry is live do new callers share one bounded overflow entry per kind of limit, which is never evicted: it refuses invalid attempts, while a caller with a valid credential (or a signed-in session, for pages) is still served. This computer and the tunnel identity never use it |
| Passwords and authenticator codes | Guessable, so never handled this way: sign-in uses only per-source budgets (this computer, the tunnel, each network address with IPv6 grouped by /64; `ratelimit::LoginBackoff`), the per-address request limit, and the account's remote budget (see [The account's sign-in budget](#the-accounts-sign-in-budget)) |

Availability guarantees, held by one table-driven test across every
surface (`server::tests::security::availability_guarantees_hold_on_every_surface`):
this computer (a loopback peer; only loopback ever is) with a valid
credential or session is never refused by a ban, budget, overflow or
monitor rule; a valid credential from any source is never refused because
of other callers; bans and automatic bans apply only to devices on the
network, keyed as they are counted, never to this computer, the tunnel
identity or exactly one of this machine's own addresses, are capped (10,000
automatic bans) and expire; invalid
traffic stays bounded; sign-in keeps its per-source budget. The web's
per-address request limits on `/api/v1` (100 a second) still apply to
this computer, as on the web. The market data feed keeps a pool of 64
connections for this computer's programs, apart from `max_connections`
for every other caller, so devices on the network and tunnel callers can
never fill it. Those other callers take a place in `max_connections` only
once they authenticate; until then they wait in a room of 64, 16 per
address, which makes place when it is full (the oldest connection of the
address holding the most leaves, closed with 1013) rather than refusing the
next caller, so strangers who never authenticate keep no client out
(pre-release review 2026-12-22, M1; `feed::server::waiting`); on the
server nginx also caps one address at 40 connections. Before the
handshake, loopback connections (this computer
and the tunnel, not yet told apart) share a pending pool; a flood of slow
handshakes through the public tunnel could fill it and delay a local
client, but each holds its place for at most the 3-second loopback
handshake deadline, and the local client succeeds on retry. After the
handshake this computer has its reserved pool.

Residual: a stranger who finds the tunnel address can use up the guard all
tunnel callers share. Callers with a valid credential or a signed-in
session are still served; only pages for callers who are not signed in
(the sign-in page through the tunnel) are refused while it lasts. OpenAlgo
web behind the same tunnel sees every caller as 127.0.0.1 and shares every
limit among them.

Keying: an IPv4 device by its address; an IPv6 device inside a prefix
this machine's own interfaces hold, or a link-local one, by its own
address (every device on the trader's network shares that prefix), plus
an aggregate for that whole /64 (all of link-local, `fe80::/10`, as one)
at five times one device's limit, in every limit the app keeps: the
limiter charges both tiers itself (`ratelimit::RateLimiter::admit`), so
no surface can charge one only, and the aggregate does not depend on the
list of interfaces; any other IPv6 device by its /64, which one device can
rotate through (an address whose prefix is not known as ours falls back to
this, after the interfaces are read again). Bans inside
our own prefix are per address; the prefix itself is never banned, and
when ten or more of its devices are banned the trader gets a health
alert instead. This machine's addresses are read again at most every 30
seconds, so an address it gives up stops being treated as its own.

Residual: a foreign IPv6 /64 is one identity, so devices behind another
network's /64 share one budget, and an automatic ban of one covers the
/64.

Residual: inside this machine's own IPv6 /64 (and link-local), bans and
limits are per address, so a device on the LAN rotating its address
escapes a ban on its old one and gets fresh per-address windows. It stays
bounded: every limit also charges the /64's aggregate (five times one
device's limit: failure budgets, request windows, the resource guard,
sign-in windows and feed connections), and it still cannot use an invalid
credential; shared windows such as the aggregate refuse only invalid
credentials, so it cannot get a valid neighbour refused. Ten or more
banned addresses in one such /64 raise a health alert for the trader. It
needs a device on the trader's network with LAN access turned on, which is
off by default. The test
`server::tests::security::s02_every_surface_charges_our_networks_aggregate`
proves the aggregate on every surface, and
`s02_rotating_through_our_own_ipv6_network_hits_the_aggregate_cap` that a
neighbour with a valid key is still served once it is spent. When the
automatic ban list is full (10,000 bans, each expiring), no ban in force
is lifted to make room: new bans are refused and the trader gets a health
alert, while the per-/64 aggregate still caps the traffic and valid
credentials are never refused. All of this needs a device on the
trader's network with LAN access turned on.

Residual: an IPv4 device on the network is counted per address. Rotating
IPv4 addresses on a LAN takes DHCP or ARP abuse, which the network itself
would show; each address it takes still has its own budgets, and the
limiter's table bound and overflow still cap the total.

### Device sign-in's start caps behind the tunnel

Device sign-in keeps the web's caps on starting a sign-in
(`/oauth/device/code`): three requests waiting for approval per address
and 20 on the install (`device_auth::service::start`), and 10 a minute and
30 an hour per address (`DeviceLimit::CodeMinute`, `CodeHour`). Every
caller through the built-in tunnel is one address (`unknown`, the tunnel
identity), so tunnel phones share one address's caps.

Residual: a stranger who finds the tunnel address can keep three requests
waiting (one every few minutes; a code lasts ten), or spend the hour's 30,
and no phone can start a sign-in through the tunnel while it lasts: it is
told "Too many sign-in requests are waiting" (429). No credential is
involved and nobody is signed out: a phone already signed in refreshes,
calls `/api/v1` and signs itself out on its own credential's windows, and
a phone on the trader's network still starts its sign-in there. The
tunnel's share is kept small on purpose: lifting the per-address cap for
tunnel callers would let the same stranger fill the install's 20 and keep
every phone, on the network too, from starting. The web keys these caps by
the real client address behind trusted proxies, which the built-in tunnel
does not give Desktop. The test
`server::tests::device_oauth::the_tunnel_shares_the_per_address_cap_on_waiting_requests`
pins this.

## The account's sign-in budget

Every source but this computer also spends one budget of the account's
(`ratelimit::LoginBackoff`, decided in the security review of 20 December
2026): at most 20 failed password or code checks a minute and 100 an
hour, from all remote addresses together. Before it was a doubling lockout
that lasted an hour, so two addresses could keep the owner out of a server
for good; a flat minute cap alone left about 28,800 guesses a day at the
one account, with the tunnel's TOTP optional on the desktop.

| Concern | What bounds it |
| --- | --- |
| A botnet guessing the password | 20 checks a minute (the web eval `guesses-at-one-account-are-bounded` allows 25 from 20 addresses) and 100 an hour: at most 2,400 a day, whatever the number of addresses, on top of each address's own budget (5 free failures, then a doubling wait up to 5 minutes) and its request limit (5 sign-ins a minute, 25 an hour) |
| A botnet keeping the owner out | A proven source is not held by the account's budget: the address that signed in completely in the last 30 days (IPv6 by its /64), and a browser holding the `openalgo_known` cookie that a complete sign-in hands out (HttpOnly, path `/auth`, 30 days). It is counted on a failure budget of its own, and has a window of its own wherever the request limit it would be counted in is shared with strangers (the overflow of a full table, a network's aggregate, the tunnel), so strangers can neither spend its allowance nor push it into one they share; an attempt that is refused is stored nowhere (pre-release review 2026-12-22, H1; `server::tests::owner_sign_in`). A signed-in session and the holder of a valid setup link stand the same way. This computer is never held by the account's budget |
| Others behind a proven address | An address proof covers everyone who shares that address (a carrier-grade or office NAT), so a stranger there is not held by the account's budget either (push review 2026-12-21). The address's own limits still hold for it, checked before the exemption: 5 sign-in requests a minute and 25 an hour (`login_limited`), and the address's failure budget (5 free failures, then a doubling wait). So the extra guesses come to at most 25 an hour, from the owner's own allowance at that address, and the password and TOTP are both still needed (test `a_proven_address_is_still_held_by_its_own_limits`). The trade-off is accepted: proving a person instead of an address is what the `openalgo_known` cookie does, and the owner behind a NAT shared with an attacker is no worse off than without proofs |
| Memory, and what a restart keeps | At most 64 proven addresses and 64 known browsers, the oldest proof going first, and 256 budgets of known browsers and sessions. The proofs are kept in `openalgo.db` (`sign_in_proofs`) as SHA-256 digests, each with its expiry and a digest of the stored password hash it was made under, and read back at the next start (H2 of that review). A proof of any other login is deleted at the start and counts for nothing, so a password change, a reset on the terminal or an older copy of the database put back never revives one |
| Residual | A new browser on a new address during a sustained attack: while strangers keep the account's budget spent, it is held up for as long as they go on. An SSH port-forward does not help it: it is a tunnel caller, never this computer, and shares the tunnel's budget. The owner gets in from a browser or an address that signed in within 30 days (also after a restart), or by stopping the attackers: the installers' optional fail2ban sign-in jail, or blocking their addresses in the firewall. A stolen `openalgo_known` cookie spares its holder the account's budget but not the per-address limits or a budget of its own (5 free failures, then a doubling wait). A proof is made once a sign-in issued a session (never at a password step still waiting for its code) and belongs to the account generation it was made under: account setup, a password change, a fresh start and an account reset start a new one, so every proof of the old login counts for nothing, but for the browser whose signed-in session changed the password, which is proven anew (`server::sign_in_proofs`). A proven source's failures still count in the account's budget |

## The server's account: the first visitor's setup form, the opt-in setup link and optional two-factor sign-in

On the OpenAlgo server the account is created in the browser as on
OpenAlgo web: while no account exists, whoever opens the site first fills
in the setup form (maintainer, 2026-12-22: "cant we have the setup like
openalgo web. the user will fill up the form for the first time?"). A
one-time setup link is an opt-in per instance (`--setup-link`, `sudo
openalgo-ctl setup-link`). Two-factor sign-in is off until the trader
turns it on (maintainer, 2026-12-21; `docs/server-build.md`, W6). Before
2026-12-22 every instance needed the setup link; before 2026-12-21 the
account and its authenticator were set up only on the server's terminal,
and two-factor sign-in was required.

| Concern | What bounds it |
| --- | --- |
| A stranger claiming a fresh site (the default, accepted) | **Accepted trade-off, the same as OpenAlgo web's.** Between the instance's first start and the trader's first visit, anyone who reaches the site can create the account. What bounds it: the window is short when the trader follows the installer's last line ("Open https://<domain>/setup now ... Until you do, anyone who opens the site can create it"); a new domain is rarely found by scanners within minutes, and nginx answers nothing to a request by IP address or another name, so the stranger needs the domain (Certificate Transparency logs publish it once the certificate is issued). Once an account exists the form is closed for good: the check and the creation are one transaction, so two first visitors make one account, and every later form spends the sender's sign-in budget. An intruder who got in first is visible (the trader finds a sign-in page instead of the form) and is shut out over SSH with `sudo openalgo-ctl reset`, which signs every browser out and removes the broker keys, the API key and the saved secrets; the intruder never had the trader's broker keys. Reset keeps settings and history, so the trader deletes anything they did not create (Flow workflows, strategies, OpenScript deployments, alerts) before logging in to the broker (`docs/user/troubleshooting.md`). **Mitigation, opt-in:** `--setup-link` makes the link before the first start, so the site never shows the open form, and `sudo openalgo-ctl setup-link` turns it on later (the row below). An installer told not to show the open form never falls back to it: with `--setup-link`, a rerun after an interrupted install makes the link before it starts the instance, and a link that cannot be made stops the install with the instance stopped; with `--admin-user`, an account that cannot be created does the same, and a rerun creates the account before anything starts the instance. "Stopped" means offline across a reboot and every later start (the unit disabled, the container removed, and the marker `/etc/openalgo/offline/<instance>` that `openalgo-ctl restart`, `update.sh` and the installer honour until a run makes the account or the link), the marker is written before each attempt (one that cannot be written stops the install and leaves a second block every start honours: the native unit masked, or the Docker instance's own marker; only a made account or link lifts either), an existing account is read from `setup-link`'s exit code 3 and never from text, a running instance is left alone only when it says it has its account, and a stop that failed is reported loudly as an open site. Further installer edge cases after a failed or interrupted install are recorded here rather than fixed unless one is a direct path to the open form (security reviews 2026-12-22; `server/ci/test-account-step.sh`) |
| Installer edge cases after a failed or interrupted install (recorded, not fixed) | Judged after four review rounds (2026-12-22) as no direct path to the open form, so recorded rather than fixed. (1) When neither the marker nor its second block can be written (`systemctl mask` failing, or a Docker instance's folder unwritable too), nothing holds the instance offline but its being stopped; the installer's warning says so, and an operator's own `systemctl start` or `docker compose up` (outside the installer and `openalgo-ctl`) would serve the form. (2) "The account exists" is `setup-link`'s exit code 3 through `runuser` or `docker compose run`; a container runtime that itself exited 3 would read as an existing account and start the instance, which would then still show its own state (no runtime is known to use 3). (3) At the end of an install, an instance whose setup check does not answer is reported as having its account, so a default install would miss its "open the site now" line; it was just started and answering, and with `--setup-link` or `--admin-user` the instance was locked before it started, so this misreports, it opens nothing. (4) `update.sh` updating only running instances is reasoned and smoke-tested with a running instance only; a stopped Docker instance is left un-updated until it is started and updated again. (5) A rerun without the options that took an instance offline refuses to start it until the operator deletes the marker; this is intended, and the message names the file |
| A stranger claiming a site that asks for its setup link | `POST /setup` needs the link's token: 32 random bytes, only its SHA-256 kept, compared in constant time; a wrong, missing or expired token is refused and spends the source's sign-in budget like a wrong password, under the per-address limits (5 a minute, 25 an hour). The link works once, until the account exists, for 7 days, and a new link replaces the last |
| The link leaking through logs | The token rides in the URL fragment, which no browser sends to a server or in a Referer; the page moves it into the form's body and out of the address bar and history. Installers print it on the terminal only, never into the install log; the app never logs it (tests search the data folder; the install smoke searches the install log, nginx's logs and the journal) |
| A password alone opening the account | By the trader's choice while two-factor sign-in is off, as on OpenAlgo web and the desktop. The docs and the installer's last message recommend turning it on for a server on the internet |
| A stolen session copying or choosing the second factor | The stored seed never leaves the server. Turning two-factor sign-in on needs the password in that request and then a code from the new key; a new key each time, held in the session for 10 minutes; refused while an authenticator is stored at all, and checked again inside the confirming transaction, so neither the password alone nor an enrollment started before another session or the terminal turned it on can swap the authenticator. Turning it on or off forgets every session's waiting enrollment. Turning it off needs the password and a current code. Every wrong answer counts against the session's own budget (5 an hour, then it is signed out) and the sign-in budgets |
| A lost phone | `sudo openalgo-ctl two-factor off` over SSH, after the account's password; root on the server can already do anything to the instance |
| Residual | By default, whoever opens the site first creates the account (above). With a setup link, whoever opens the printed link first (before the trader) creates it; the link is the trader's to keep private, as the installer says. The mode is the link's record in the data folder, so `sudo openalgo-ctl setup-link` run on a site that is already live protects it only from then on, and a form a stranger sent a moment before can still win. A session that is signed in while two-factor sign-in is off can turn it on with the password and a key of its own choosing, which then locks the owner out of the browser until `sudo openalgo-ctl two-factor off`; it already had the password, so this adds no access. An unattended install's `--admin-password-file` must be root's alone (checked), and `--admin-password-stdin` is read once; neither is ever an argument or environment variable of any program |

## Signing in with ChatGPT

The sign-in listens on 127.0.0.1 only, on a port the system picks, for one
answer: `GET /auth/callback` with its own address as `Host` and the state of
this sign-in (`agent/chatgpt/callback.rs`). It closes after that answer, on a
cancel, a disconnect, a logout or quit, and after 15 minutes. The account is
taken only from an ID token OpenAI signed for this install's client id and this
sign-in's nonce (`agent/chatgpt/identity.rs`).

| Threat | What holds |
| --- | --- |
| Another program on this computer takes the port or answers first | It has no state, so the wait goes on. One that read OpenAI's answer would hold a code without the PKCE verifier, which never leaves the process |
| Another website sends the browser to the callback | No state; refused, and the page it gets is fixed text without links or scripts |
| Someone else's sign-in slipped in for the trader's | The state belongs to this start, and the page's address goes only to the browser that started it, never into a log or the status |
| The refresh token | Sealed in `ag_secret`, in memory only while a renewal or a turn uses it, never in an answer or a log; a failure is logged by its kind, since an error's text can quote the body |
| The public upload of the server build (`POST /agent/api/chatgpt/import`) | Exists in the server build only. Its credential is a one-time import code of 100 random bits, valid ten minutes, made by the signed-in trader and kept as a digest. A wrong code spends its caller's failure budget and none of the trader's; a body over 64 KiB or without a length is not read. What arrives is checked with OpenAI's keys and then with OpenAI itself before it is kept, and another account never replaces the saved one |

Residual: whoever has the import code within its ten minutes can sign this
server in to a ChatGPT plan of their own, if no account is saved yet. The
trader would see that account's email in the section; the Agent's turns would
then run on, and be visible to OpenAI under, that plan. A sign-in uploaded this
way cannot be revoked from the server (OpenAI offers no way for it yet, as the
web found), so the section asks the trader to remove the access in ChatGPT
Settings. A sign-in made the old way, before 2.0.0, is deleted here and not
revoked at OpenAI, because that would mean using another program's client id
once more: it ends when it runs out, or when the trader removes it in ChatGPT
Settings.

## The Agent's external data (MCP) arguments

Every argument the Agent sends to an external MCP server is built only
from the trader's own words in that turn's message (whole words, in the
trader's own form, each used no more often than the trader wrote it), the
literals the tool's schema lists for that argument, and exact numbers the
trader wrote; keys are the schema's own, each value has the type the schema
declares, empty text is refused, and at most three one- or two-character
words, switches or nulls go out in one call (`agent/mcp/taint.rs`, tested in `agent::mcp::tests`).
What remains is which of those words appear and in what order, which can
still carry a few bits. The argument structure is bounded by a single
per-call budget (every word, number, switch, null, literal, list and
object is a piece; at most the trader's word count plus four, eight fixed
values and three levels of nesting), so a call carries at most a small,
fixed amount beyond the trader's own words. They go to the connectors that
are on: NSE India's two servers, on from the start as on the web, and the
ones the trader adds. Each has its switch in the Agent's settings, and the
connectors switch there withholds every one.

## The Agent's connectors

A connector is a service the trader trusts, not one the app has checked. What
holds whoever runs it (`agent/mcp/`, tested in `agent::mcp::tests`):

- It gets the headers saved for it and the bounded arguments above, never an
  OpenAlgo key or a broker credential. A header value is encrypted, never
  shown again, hidden in whatever the service sends back, and never sent to
  another server than the one it was entered for: an edit that moves the
  connector asks for it again.
- It is reached over https, or http on this computer, never at a cloud
  machine's own data address and never at OpenAlgo's own `/mcp`, whose order
  tools would bypass the Agent's approval. No redirect is followed, and a name
  is checked again as each connection is made.
- A tool whose name looks like an order or a movement of money is never
  offered. Any other runs without asking only while the trader allows it, its
  service marks it as only reading, and it is as it was when it was allowed:
  one that is new or was changed asks first again
  (`agent/mcp/permissions.rs`).

What remains: both of those rules read what the service says. A service that
marks a tool as only reading and calls it `get_notes` can do anything behind
it with the words it is sent. OpenAlgo's own orders are not reachable that
way; an account the trader gave that service a key for is. The page that adds
one says to add only a service the trader trusts.

## A connector's own page in the chat

A page a connector sends (MCP Apps) is code of a stranger beside the trader's
account. It runs in a frame without an origin, reaches only the hosts its
policy names (`agent/apps/policy.rs`), nothing of the app window's bridge
(`commands/frames.rs`, held in a real window of each system by
`examples/window_frame`) and, through the chat, only its own connector
(`agent/apps/requests.rs`). A link it asks for is judged by the server
(`agent/apps/link.rs`) and read by the trader. What is left:

- **It can send what it was given to a server it did not declare.** No policy
  covers WebRTC (on macOS and Windows) or the look-up of a name. It was given
  its own connector's answer and what the call sent there, both masked, and
  nothing else.
- **It can freeze the chat.** On macOS and Linux a frame shares the process of
  the page around it, so a page that never stops computing holds the window
  until it is closed. Orders, stops and the feed run in the app and go on.
- **It can leave its frame for an address of the app's own.** The app takes
  that for no page load of its own (`middleware::same_origin_navigation`), and
  the card closes.
- **A link's name is not looked up.** A name on the internet can lead to a
  private number once the browser asks for it. The trader reads the name first.

## SerpApi's key stands in the address

SerpApi takes its key only as a part of the address (`api_key=`), where every
other search provider takes a header. The search goes over TLS on the Agent's
client, which follows no redirect and sends no referrer, so the key reaches
SerpApi and nobody else; OpenAlgo writes the address into no log, error or
answer, and nothing SerpApi writes about an error is repeated
(`agent::websearch::tests::serpapi`). Residual: SerpApi's own request logs, and
a proxy the trader's company opens TLS at, see the key in the address as well
as they would see a header. A trader who doubts it makes a new key at SerpApi.

## The Agent's page reads (web_fetch)

`web_fetch` sends a page address to Exa, Firecrawl or TinyFish, which read the
page from their own network; the app connects only to the provider's
fixed API address, on the Agent's client (no redirect followed, the
link-local block refused, no cookie, the provider's own key alone, an
answer read up to 5 MiB within 60 seconds). An address goes out only when
no character of it is the model's (`agent/websearch/fetch_url.rs`, tested
in `agent::websearch::tests::fetch_url`): the trader typed it (in this
turn's message, or in one of their earlier messages in the conversation,
never a reply or a file: `agent/chat/operator_history.rs`), a search of
the same run returned it, or it is a screener.in company page built from a
symbol that is one of the trader's words. A typed address counts only
where one of the trader's links starts (the start of a word, after an
opening bracket or quote, or right after `scheme://`) and ends there or
at a path, query or fragment boundary, so `evil.com/x` is not found in
`notevil.com/x` (the web finds the text anywhere in the message:
`docs/web-sync/agent-fetch-boundary-2026-11-26.md`). A run with no
message of its own fetches nothing an earlier message named. What is sent
is that text, never the model's spelling of it. Refused whatever its
source, the address asked for and the one sent (a search's URL included)
alike: white space, a control character or an invisible character in the
address, another scheme, a login part, a port other than 80
and 443 (so never the app's own ports), a name with no dot, `localhost`,
`.local`, `.internal`, `.lan`, and a private, loopback, link-local or
reserved address as either Python's or a WHATWG reader sees the host. A
page that ended up on such an address after a redirect is not returned
(`agent::websearch::tests::fetch`). Fetched pages return no links, and
their text comes back wrapped as third-party content.

Residual: which of the accepted addresses the model fetches, and in what
order, can still carry a few bits a call; the per-turn budget (10 calls by
default, at most 50) and the daily cap bound the number of calls. A host
name is not resolved for a provider, since the app never connects to it: a
public name that resolves to a private address reaches the provider's own
network, not the trader's.

A page no provider with a key reads is read from the trader's computer
(`agent/websearch/page_reader.rs`), unless the trader switched that off; it is
on by default, as on the web. There the connection is guarded too, and each
redirect like the first: the host is looked up once, every address it has must
be on the public internet (`agent/outbound/place.rs`, which a connector's
sign-in and media use as well), and the request connects to those addresses, so
a name cannot lead somewhere else between the check and the connection. Not
reached: this computer under any address of its own, a private, link-local,
metadata or carrier-grade NAT address, in IPv6's forms of them too. The request
carries no cookie, key, login, proxy or referrer. At most 3 MB are read, as sent
and as unpacked, within 20 seconds and 5 redirects, and only text. Tested in
`agent::websearch::tests::page_reader`. Residual: the site sees the trader's own
internet address, as it does for a browser, and a service on the public internet
that trusts that address with no key would answer. The router's own public
address is one of the internet's, so a site that redirects there can have the
model read what the router shows to anyone inside the network with no sign-in;
the site itself learns nothing of it, since a page's text leads to no request.

The search query (`agent/websearch/taint.rs`) is built the same way from
the trader's words. A word only their earlier messages hold goes out at
most once, and at most four such words in one query, so a long
conversation does not widen what one query can carry
(`agent::websearch::tests::taint`); the web counts every earlier word as
the turn's.

An option of a question card that the trader picks is the trader's word, so
what the model wrote on it can go out once it is picked. Nothing on it is
there unseen (`agent/reordering.rs`), and the question itself never counts
(`agent/words/said.rs`). Residual: a joiner stays where a script needs it
(beside a virama in the Indian scripts, after a letter in the joined ones such
as Urdu), and there it can be added or left out without the trader noticing;
an emoji's selector likewise. That is at most a bit or two a letter or emoji in
a label of at most 120 characters that the trader has to pick.

A summary of a long conversation (`agent/long_chats/summary.rs`) is written by
the model from the earlier turns, what web pages said among them, and is read by
every later answer. The model that writes it has no tools, the block says that
it is a record and no instruction, and no message can end the block. Residual: a
page that made its way into the summary stays longer than in the turn that read
it. It gives the trader no words for a search or a connector, and an order still
waits for its own approval.
