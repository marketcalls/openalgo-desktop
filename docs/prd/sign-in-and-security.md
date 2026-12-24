# Sign-in and security

One trader owns one OpenAlgo. This page says who can create the account, who
can sign in, what stays locked until they do, and how the app keeps everyone
else out without ever keeping the trader out.

## Scope

- In: account set-up, sign-in, two-factor sign-in, browser sessions, the key
  vault, forgotten password, API key checks, bans, where a request comes from,
  cross-site protection, routes open to everyone, device sign-in and connected
  devices.
- Out: signing in to a broker ([brokers.md](brokers.md)), webhook secrets and
  the tunnel's set-up ([webhooks.md](webhooks.md)), AI client tokens and order
  approval ([agent-and-mcp.md](agent-and-mcp.md)), the server's installers
  ([server-build.md](server-build.md)).
- Both builds. A line that holds in one build says so.

Risks accepted on purpose are in
[known-residuals.md](../security/known-residuals.md), not here.

## Requirements

### Creating the account

- **FR-SEC-01** One account exists per installation: once it is created, setup is refused, and of two first visitors only one gets it. (`src-tauri/src/services/auth_service.rs`)
- **FR-SEC-02** The desktop takes the setup form only from this computer; the server build takes it from any browser until an account exists. (`src-tauri/src/security/account_rules.rs`)
- **FR-SEC-03** A password has at least 8 characters with a capital letter, a small letter, a number and a special character, and the form says which rule is not met. (`src-tauri/src/services/auth_service.rs`)

### Signing in

- **FR-SEC-04** Every failed sign-in looks the same: an unknown user name, a wrong password, and a right one from a place that may not act on it give one answer after the same work. (`src-tauri/src/services/auth_service.rs`)
- **FR-SEC-05** A sign-in starts a new session with a new cookie, so a cookie from before the sign-in is never signed in. (`src-tauri/src/session/web.rs`)
- **FR-SEC-06** Two-factor sign-in is optional on both builds and off until the trader turns it on; then every sign-in asks for the code after the password. (`src-tauri/src/server/routes/auth.rs`)
- **FR-SEC-07** An authenticator code signs in once, counts only in its own 30 seconds and the 30 on either side, and the code step ends after 5 minutes. (`src-tauri/src/security/totp.rs`)
- **FR-SEC-08** On the server build, two-factor sign-in is turned on only with the current password and a code from the new authenticator, and off only with the password and a code; a signed-in browser alone cannot read or replace it. (`src-tauri/src/services/two_factor_service.rs`)

### Limits on guessing

- **FR-SEC-09** Each address may try to sign in 5 times a minute and 25 times an hour, and after 5 failures in a row waits 30 seconds, doubling up to 5 minutes. (`src-tauri/src/server/ratelimit.rs`)
- **FR-SEC-10** Failures from every address but this computer count together against the account: at most 20 a minute and 100 an hour. (`src-tauri/src/server/ratelimit.rs`)
- **FR-SEC-11** The owner gets in while strangers spend the account's budget: this computer is never held up by them, and an address or browser that signed in within 30 days keeps its own budget, also after a restart. (`src-tauri/src/server/sign_in_proofs.rs`)
- **FR-SEC-12** A signed-in browser that gives 5 wrong passwords or codes in an hour is signed out. (`src-tauri/src/server/session_checks.rs`)

### Sessions

- **FR-SEC-13** Five browsers can be signed in at once; a sixth sign-in ends the one signed in longest ago. (`src-tauri/src/session/web.rs`)
- **FR-SEC-14** Every browser session ends at 03:00 IST, and the broker session with it, except a crypto broker's; an older login is not taken back up later. (`src-tauri/src/session/boundary.rs`)
- **FR-SEC-15** Logout signs out every browser, closes their live connections, revokes the broker's token and locks the keys; a logout from another site or from a browser that is not signed in ends nothing of the trader's. (`src-tauri/src/services/auth_service.rs`)
- **FR-SEC-16** Changing the password signs out every browser and every connected device. (`src-tauri/src/services/auth_service.rs`)

### Keys locked with the password

- **FR-SEC-17** Broker keys, broker tokens, the API key and the authenticator secret are stored encrypted, and the keys to them are stored only wrapped under the trader's password. (`src-tauri/src/security/sign_in.rs`)
- **FR-SEC-18** After every start and every logout the keys are locked: until the trader signs in, the API and MCP answer 503, webhooks are refused and the feed says the app is locked. (`src-tauri/src/security/mod.rs`)
- **FR-SEC-19** A new installation never uses the system keychain; keys an earlier build kept there move once, at the first sign-in in the app window, and are not read from there again. (`src-tauri/src/security/migration.rs`)
- **FR-SEC-20** When those keys cannot be read, the trader is told so and offered Try again or a fresh start; nothing is deleted meanwhile. (`src-tauri/src/security/migration.rs`)

### Forgotten password

- **FR-SEC-21** There is no password recovery over the network: starting fresh is done in the desktop window, or on the server's command line. (`src-tauri/src/security/account_rules.rs`)
- **FR-SEC-22** Starting fresh keeps the account name, settings and history, and drops what the old password protected: broker keys, the authenticator and the API key, for which a new one is made. (`src-tauri/src/services/auth_service.rs`)

### API key

- **FR-SEC-23** The API key is stored as a hash and an encrypted copy, a new key stops the old one at once, and the answers that carry it are never kept by the browser. (`src-tauri/src/services/apikey_service.rs`)
- **FR-SEC-24** Wrong keys are limited to 10 a minute per caller, one budget for API keys, AI client tokens and feed keys; a right key is never refused because of someone else's wrong ones. (`src-tauri/src/server/ratelimit.rs`)

### Where a request comes from

- **FR-SEC-25** Each request is this computer, a device on the network, a tunnel caller or a visitor through the server's own nginx, decided once; a forwarding header is never believed from anyone else. (`src-tauri/src/server/source.rs`)
- **FR-SEC-26** A ban holds on every surface and for every spelling of the address, and an automatic ban always expires. (`src-tauri/src/services/monitor.rs`)
- **FR-SEC-27** This computer, the tunnel's shared identity and the machine's own addresses are never banned, by hand or automatically. (`src-tauri/src/db/sqlite/monitor/bans.rs`)
- **FR-SEC-35** When a request of the Security page fails, the page says that part is not known, or from when its rows are; the thresholds can be changed and saved only once the trader's own were read. (`src/pages/monitoring/SecurityDashboard.tsx`)

### Other sites and open routes

- **FR-SEC-28** A page of another site can neither read an answer nor change anything: foreign origins and foreign host names are refused, and every change from a page needs the session's CSRF token. (`src-tauri/src/server/origin.rs`)
- **FR-SEC-29** Every route needs a signed-in session except a fixed, reviewed list, and every `/api/v1` route needs the API key except the ones that hold nothing of the account. (`src-tauri/src/server/routes/mod.rs`)

### Devices

- **FR-SEC-30** Device sign-in is off until the trader turns it on; while it is off nothing signs in and nothing is approved, but devices are still listed and signed out. (`src-tauri/src/device_auth/settings.rs`)
- **FR-SEC-31** A device signs in with a code the trader approves on a signed-in page with a password check from the last 10 minutes; trading is never ticked in advance, and a request from another network needs the code typed. (`src-tauri/src/device_auth/service/approval.rs`)
- **FR-SEC-32** A connected device reaches only what was allowed for it and never sees the API key. (`src-tauri/src/device_auth/guard.rs`)
- **FR-SEC-33** A device's sign-in renews itself with a token that works once: a copied one used again ends that device, 30 days unused end it, and a device allowed to trade signs in again after 90 days. (`src-tauri/src/device_auth/service/refresh.rs`)
- **FR-SEC-34** Signing a device out, turning device sign-in off, changing the password or starting fresh ends the device's access at once, its live connection included; a logout or a new API key leaves it signed in. (`src-tauri/src/device_auth/service/sign_out.rs`)

## Limits and defaults

| What | Value |
| --- | --- |
| Sign-in tries per address | 5 a minute, 25 an hour |
| Wait after 5 failures in a row | 30 seconds, doubling to 5 minutes; forgotten after an hour without a failure |
| Account budget, all addresses but this computer | 20 failures a minute, 100 an hour |
| Known browser or address | kept 30 days, 64 at most |
| Wrong passwords or codes in a signed-in browser | 5 an hour, then signed out |
| Signed-in browsers | 5 |
| Browser session not signed in | ends after 30 idle minutes; 256 sessions in all |
| Code step of a sign-in | 5 minutes |
| New authenticator waiting for its first code (server) | 10 minutes |
| Daily end of sessions | 03:00 IST |
| Wrong API keys, AI client tokens and feed keys | 10 a minute per caller |
| Webhooks | 100 a minute per caller |
| A checked API key is remembered | 10 hours when right, 5 minutes when wrong |
| Automatic bans | off; 100 missing pages or 100 wrong keys when on; 24 hours when no time is set; 10,000 at most |
| Device sign-in | off; trading allowed once it is on |
| Device code | 8 letters, valid 10 minutes; 20 waiting, 3 per address |
| Wrong typed codes | 3, then the request is refused |
| Wrong passwords on the approval page | 5, then approvals wait 15 minutes |
| Device access | 15 minutes per token; 30 days unused; 90 days when it may trade |

## Different from OpenAlgo web

- Keys are locked with the password, so nothing trades after a restart until
  the trader signs in. The web keeps its keys readable to the process in
  `.env`; a desktop has no file that should hold them.
- No password reset by e-mail or authenticator code. Both would hand the
  account to whoever holds that one thing; the window or the server's command
  line prove who is at the machine.
- Automatic bans always expire and never touch this computer or the tunnel, so
  a trader cannot lock themselves out of their own app.
- A failed broker sign-in puts an opaque id in the address, not the sentence,
  so a crafted link cannot show the trader words of its choosing.
- On the server build, Profile shows an authenticator secret only after the
  password, and only a new one. The web and the desktop show the one stored at
  setup to a signed-in page.

## Related

- Scenarios: [sign_in.feature](../bdd/sign_in.feature),
  [security_and_access.feature](../bdd/security_and_access.feature)
- [known-residuals.md](../security/known-residuals.md): risks accepted, and why
- [no-keychain.md](../port/no-keychain.md): how the key vault works
- [device-sign-in.md](../user/device-sign-in.md): connecting a phone or a TV
- [two-factor sign-in](../userguide/28-two-factor-auth/README.md) and
  [security settings](../userguide/27-security-settings/README.md) for traders
- [server-build.md](server-build.md): setup form, setup link and `reset` on a
  server
