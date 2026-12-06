# OpenAlgo Mobile on OpenAlgo Desktop: what to build

What OpenAlgo Desktop needs so the OpenAlgo Mobile app (0.2.0 and later)
can sign in to it and use it as it uses OpenAlgo web. Written 30 November 2026,
against OpenAlgo web 2.0.3.8 and OpenAlgo Desktop 1.0.11. It started as a
build list; Desktop 1.0.11 builds every item in it, and the notes below say
where Desktop differs from the web.

## Where things stand

- **The app signs in with device sign-in only.** It never asks for an API
  key. The phone shows a short code and a QR code; the trader approves it on
  the OpenAlgo web pages (`/device`) and ticks what the phone may do; the
  phone then holds short-lived tokens, never the API key. OpenAlgo web has had
  this since 2.0.3.7 (hardened in 2.0.3.8).
- **Desktop 1.0.11 has device sign-in**, for OpenAlgo Mobile and OpenAlgo TV
  (`clients_supported` lists both). It is off until the trader turns it on in
  **Admin, Device sign-in** (`/admin/device-sign-in`). A phone reaches
  Desktop on the local network with **Allow access from other devices** on;
  through Desktop's built-in ngrok tunnel it can sign in and use `/api/v1`,
  but not the live feed (`reachable_from_network` is `false` there). While
  Desktop is locked (after it starts and after every logout, until the trader
  signs in on the computer) devices get `404 server_not_ready` and 4403
  "OpenAlgo is locked"; nobody is signed out. Desktops before 1.0.11 still
  get the app's "does not offer device sign-in yet" screen.
- **Everything else the app uses, Desktop already serves**: `/api/v1` and the
  market data WebSocket, with the same requests and replies as OpenAlgo web.
  Device sign-in adds a second way to authenticate those same calls.

## How the app tells Desktop from web

`GET /auth/app-info` answers the same on both today:
`{"status": "success", "version": "...", "name": "OpenAlgo"}`. The app reads,
in this order:

1. `product` in the device discovery document (below);
2. `product` in `/auth/app-info`;
3. the version's shape: a three-part version with major 1 (`1.0.11`) is
   Desktop; OpenAlgo web is four-part 2.x (`2.0.3.8`).

**Build:** add `"product": "desktop"` to both replies. `"desktop"` is the only
value the app reads as Desktop; any other string means OpenAlgo web. Keep
`"name": "OpenAlgo"` as it is. Once the field is there, Desktop may number its
releases however it likes.

## Build list

In order. Items 1 to 6 are what the app needs to sign in and work; 7 and 8
are optional (the app copes without them).

1. `product` in `/auth/app-info` (above).
2. Device discovery at `GET /.well-known/openalgo-device`.
3. The three device endpoints: `/oauth/device/code`, `/oauth/device/token`,
   `/oauth/device/revoke`.
4. The approval page `/device` and the **Connected devices** page `/devices`.
5. Device access tokens accepted on `/api/v1` (Bearer) and on the WebSocket.
6. A switch for device sign-in in Desktop's Admin, off by default.
7. Chart sync's device read routes (optional).
8. The network rules (plain HTTP only from the local network).

The reference implementation is OpenAlgo web on `main` (2.0.3.8):

| What | OpenAlgo web file |
| --- | --- |
| Design, decisions and threat model | `docs/prd/device-auth.md` |
| User guide (approval, permissions, proxies) | `docs/userguide/device-sign-in.md` |
| Device and chart sync routes | `docs/api/README.md` |
| WebSocket with a device token | `docs/prompt/websockets-format.md`, "Signed-in devices" |
| Discovery, code, token, revoke | `blueprints/device_oauth.py` |
| Approval and Connected devices session API | `blueprints/devices.py` |
| Admin switch | `blueprints/admin.py` (`/admin/api/device-sign-in`), `utils/device_auth/settings.py` |
| Grants, refresh rotation, sign-out | `services/device_auth_service.py` |
| Tokens, scopes, client address, audit | `utils/device_auth/` |
| WebSocket side | `websocket_proxy/device_auth.py` |
| Pages | `frontend/src/pages/DeviceApprove.tsx`, `ConnectedDevices.tsx`, `admin/DeviceSignIn.tsx` |
| Chart sync | `docs/prd/chart-sync.md`, `blueprints/chart_sync.py` |

The same contract is documented for users at docs.openalgo.in, under
"Device Sign-in API".

## 2. Discovery: `GET /.well-known/openalgo-device`

Keyless, no cookie, `Cache-Control: no-store`. Every URL in it is built from
the `Host` the phone used (validate it), never from a configured address, so
a phone on the LAN and a phone on a tunnel each get their own.

While device sign-in is on:

```json
{
  "device_sign_in": true,
  "device_auth_version": 1,
  "product": "desktop",
  "openalgo_version": "1.1",
  "device_authorization_endpoint": "http://192.168.1.20:5000/oauth/device/code",
  "token_endpoint": "http://192.168.1.20:5000/oauth/device/token",
  "revocation_endpoint": "http://192.168.1.20:5000/oauth/device/revoke",
  "verification_uri": "http://192.168.1.20:5000/device",
  "grant_types_supported": [
    "urn:ietf:params:oauth:grant-type:device_code",
    "refresh_token"
  ],
  "token_endpoint_auth_methods_supported": ["none"],
  "clients_supported": ["openalgo-mobile", "openalgo-tv"],
  "scopes_supported": ["read:market", "read:account", "write:orders", "read:charts"],
  "scopes_reserved": [],
  "api_bearer": true,
  "websocket": { "url": "ws://192.168.1.20:8765", "reachable_from_network": true },
  "chart_sync": {
    "version": 1,
    "state_endpoint": "http://192.168.1.20:5000/chart-sync/api/state",
    "module_endpoint": "http://192.168.1.20:5000/chart-sync/api/modules/",
    "instrument_endpoint": "http://192.168.1.20:5000/chart-sync/api/instrument"
  }
}
```

While it is off, or cannot work:

```json
{ "device_sign_in": false, "device_auth_version": 1, "reason": "turned_off", "product": "desktop" }
```

`reason` is `turned_off` (the admin switch) or `server_not_ready` (a signing
key or table that could not be prepared).

What the app checks (anything else makes it refuse to sign in there):

- `device_auth_version` is `1`, and `api_bearer` is `true`.
- `clients_supported`, if present, contains the app's own client id:
  `openalgo-mobile` for OpenAlgo Mobile, `openalgo-tv` for OpenAlgo TV. Desktop
  signs in both, as the web does; the TV app asks for no trading unless it
  names `write:orders`.
- Each of the four URLs is the phone's own origin (scheme, host, port) plus
  exactly `/oauth/device/code`, `/oauth/device/token`, `/oauth/device/revoke`
  and `/device`, with no query or fragment. The app never sends a token
  anywhere else.
- `scopes_supported` contains at least `read:market` and `read:account`.
- `websocket.url` is the feed's address for this phone. Set
  `reachable_from_network: false` when the feed listens on `127.0.0.1` only,
  so the app can say "turn on access from other devices" instead of failing.
- `chart_sync` is optional. Leave the whole block out if Desktop has no chart
  sync; the app then hides its chart sync line. If present, its three URLs
  follow the same origin-plus-path rule and `version` is a positive integer.
- A 404 or an HTML page at this path means "no device sign-in here"
  (today's Desktop, which the app shows its "not yet" screen for).

## 3. The device endpoints (RFC 8628 and RFC 7009)

All three take `application/x-www-form-urlencoded`, never set a cookie, send
`Cache-Control: no-store`, and are exempt from CSRF (a phone holds no
cookie). Errors are JSON: `{"error": "...", "error_description": "..."}`. The
app shows `error_description` to the trader as it is, so write it for them.

**`POST /oauth/device/code`** with `client_id=openalgo-mobile`, `scope`
(space-separated) and `device_name` (the phone's name, shown on the approval
page). Answer:

```json
{
  "device_code": "<opaque, 43+ characters>",
  "user_code": "BDKF-QRTW",
  "verification_uri": "http://192.168.1.20:5000/device",
  "verification_uri_complete": "http://192.168.1.20:5000/device?user_code=BDKF-QRTW",
  "expires_in": 600,
  "interval": 5
}
```

The app expects the user code as two groups of four letters from
`BCDFGHJKLMNPQRSTVWXZ` (no vowels, no look-alikes), joined by a hyphen. Codes
last ten minutes and work once.

**`POST /oauth/device/token`**, two grants:

- `grant_type=urn:ietf:params:oauth:grant-type:device_code`, `device_code`,
  `client_id`: the phone polls every `interval` seconds. Answer
  `authorization_pending` until the trader decides, `slow_down` (with a new
  `interval`) if it polls too fast, `access_denied` if they press Deny,
  `expired_token` after ten minutes.
- `grant_type=refresh_token`, `refresh_token`, `client_id`, optional `scope`
  to narrow.

Success, for both:

```json
{
  "access_token": "<signed JWT>",
  "token_type": "Bearer",
  "expires_in": 900,
  "refresh_token": "<opaque>",
  "scope": "read:market read:account",
  "device_id": "<stable id of this signed-in device>"
}
```

- Access tokens last 15 minutes. Web signs them RS256 with a `kid` and
  checks them on every request against the device's sign-in, so a signed-out
  device stops within seconds.
- Refresh tokens rotate on every use. Keep each used one (as a digest, never
  in clear) so that presenting an old one again is caught as reuse, and that
  signs the whole device out.
- **`invalid_grant` signs the phone out**: the app deletes its tokens and goes
  back to sign-in. Answer it only for a token that is really dead (unknown,
  revoked, reused, lapsed). Never answer `invalid_grant` because device
  sign-in is turned off or the server is busy: see below.

**`POST /oauth/device/revoke`** with `token` (a refresh token) and
`client_id`: the app's own Sign out. Always answer 200 with `{}`, known token
or not. Sign the whole device out, also when the token presented was one
already rotated. Keep it working while device sign-in is turned off.

Desktop: while OpenAlgo Desktop is locked (after it starts, until the trader
signs in on its computer, and after every logout), revoke answers **404**
`server_not_ready` and signs nothing out: checking the token needs a key
that only the trader's sign-in opens. On that 404 the app keeps its refresh
token, reads discovery again and sends the revoke again once discovery says
ready. An app that drops its tokens on that answer leaves the device signed
in until the trader signs it out on Connected devices. A revoke the server
is too busy to take (429 `temporarily_unavailable`) is also sent again,
after `Retry-After`.

**While device sign-in is off or not ready**, `code` and `token` answer
**404** with `{"error": "turned_off", ...}` or `{"error": "server_not_ready",
...}`. The app reads a 404 as "read discovery again", which says why; the
phone stays signed in and works again when the switch comes back on.

## 4. The approval page and Connected devices

- **`/device`** (the `verification_uri`), opened by the phone's
  **Approve in browser** button or by scanning the QR code, with the code
  filled in from `?user_code=`. It needs the trader signed in to Desktop (web
  also asks for a password check within the last ten minutes before
  approving, with a lock after five wrong tries). It shows the app's name,
  the device name, when and from which address the request came, and the four
  permissions:

  | Permission | Scope | Ticked by default |
  | --- | --- | --- |
  | Market data | `read:market` | Yes |
  | Account | `read:account` | Yes |
  | Trading | `write:orders` | Never: the trader ticks it |
  | Charts | `read:charts` | Yes (only if chart sync is built) |

  When the request came from a different network than the browser, web hides
  the code and asks the trader to type it, so a link someone sends cannot be
  approved blind. Desktop on a home network may keep this simpler, but keep
  Trading unticked by default.
- **`/devices`**: every signed-in device with its permissions, when and from
  where it was last used, and Sign out for one or all. A password change or
  reset signs every device out.

## 5. Device tokens on `/api/v1` and the WebSocket

- **`/api/v1`**: accept `Authorization: Bearer <access_token>` in place of
  `apikey`. The request body is the same as with an API key, without `apikey`.
  Each endpoint needs a scope: market data `read:market`, books, funds,
  positions and strategy reads `read:account`, anything that places, changes
  or cancels an order `write:orders`. Refuse an endpoint with no scope.
  OpenAlgo web's map of all 77 endpoints is in its
  `utils/device_auth/` scope catalogue and in the "Bearer Tokens" API page.
  A request with an API key works exactly as today.
- **WebSocket** (8765): the phone sends
  `{"action": "authenticate", "access_token": "<token>"}` instead of
  `api_key`. Answer as web does (`auth_method: "device"`), and enforce the
  scopes per action: `subscribe`, `unsubscribe` and `unsubscribe_all` need
  `read:market`; `subscribe_orders` and `unsubscribe_orders` need
  `read:account`; `authenticate`, `ping`, `get_broker_info` and
  `get_supported_brokers` need only a valid token. Refuse anything else for a
  device connection, with `NOT_PERMITTED`.
- **Close codes the app acts on:**

  | Close | When | What the app does |
  | --- | --- | --- |
  | `4401` | The access token expired or is not valid yet | Refreshes and reconnects |
  | `4403` | The device was signed out, device sign-in was turned off, or (Desktop) OpenAlgo Desktop was locked | Stops the feed; one refresh tells it which |
  | `1012` | The server is restarting the feed (a broker re-login) | Reconnects at once |

  When device sign-in is turned off, close every device socket with `4403`
  right away and sign nobody out.

## 6. The switch in Admin

OpenAlgo web keeps device sign-in's settings in its database, edited on
**Admin, Device sign-in** (`/admin/device-sign-in`), applied without a
restart, with nothing in `.env`. Build the same for Desktop:

- **Device sign-in**: off on a new install and after an upgrade.
- **Allow devices to trade**: on. Off means no device can be given Trading or
  place an order.
- Web also has **Trusted proxies** and **Client IP header** for nginx, Docker
  and tunnels. Desktop needs at most its ngrok tunnel case (see 8).

**Where the page lives:** Desktop 1.0.11 uses `/admin/device-sign-in`, as web
does, so the app's "turned off" button can open that path on Desktop too.

## 7. Chart sync (optional)

OpenAlgo web's `/trading` saves its chart setup (studies and their settings,
chart settings, drawings, OpenScript studies) to the server, and a phone with
the Charts permission reads it through `GET /chart-sync/api/state`,
`/chart-sync/api/modules/<hash>` and `/chart-sync/api/instrument`. If Desktop
does not build it, leave `chart_sync` out of discovery and `read:charts` out
of `scopes_supported`; the app then hides the chart sync line. Details:
OpenAlgo web `docs/prd/chart-sync.md`.

## 8. Network rules

- A phone reaches Desktop only with **Allow access from other devices** on
  (App and Market data addresses `0.0.0.0`). Discovery's
  `websocket.reachable_from_network` should say `false` while the feed is on
  `127.0.0.1`.
- **Plain HTTP only from the local network.** Web refuses `code` and `token`
  over plain `http` from an internet address ("Use this server's https address
  to sign in.") and, from 2.0.3.8, from any client whose network it cannot
  tell. Through Desktop's ngrok tunnel the phone comes in over `https`, which
  is fine; a plain `http` request that arrives through the tunnel must not be
  treated as local.
- `/oauth/device/revoke` stays accepted over plain HTTP on purpose: by the
  time it is read, the token has crossed the network, and accepting it ends
  the device.

## What the app assumes Desktop does

The app switches some behaviour on by server version. OpenAlgo web's floors
are 2.0.x numbers, so the app has a separate table for Desktop. Device sign-in
first ships in Desktop 1.0.11, so `1.0.11` is the floor for every entry (any
Desktop that can sign in has each of them, except the pandas backtesters noted
below):

| Feature | What the app expects |
| --- | --- |
| `authDeadline` | The feed closes a connection that has not authenticated after 15 seconds, with 4401 `auth timeout` |
| `orderStream` | `subscribe_orders` works on the WebSocket and order updates arrive on it (a connection with `read:account`) |
| `portfolioTools` | `/api/v1/portfolio/backtest` and `/api/v1/sip/backtest` exist. Desktop has no pandas backtesters, so the app probes them and greys those three tools out when they answer 404; nothing to build unless Desktop adds them |
| `optionchainGreeks` | `/api/v1/optionchain` accepts `with_greeks` |
| `json404` | An unknown `/api/v1` route answers a JSON 404, not an HTML page |
| `sectorRotation` | `/api/v1/sectorrotation` exists |
| `omitsAbsentTickFields` | A tick leaves out a field it does not have, rather than sending 0 |
| `close1012` | The feed closes with 1012 when it restarts, instead of going silent |
| GTT | `/api/v1/placegttorder`, `modifygttorder`, `cancelgttorder`, `gttorderbook` in live and sandbox modes |
| Exchanges | Search and quotes for CRYPTO, NCO and the index exchanges, where the broker has them |

## Testing with the app

- The app's repository (`marketcalls/openalgo-mobile`) has a mock server with
  a `desktop-1.0.11` profile and an end-to-end flow,
  `e2e/desktop-not-yet.yaml`, for today's Desktop. When Desktop ships device
  sign-in, the app team adds a profile for that release.
- By hand: turn on access from other devices, turn device sign-in on in
  Admin, enter `http://<this computer's IP>:5000` in the app, approve the code
  on `/device`, then check that live prices stream, an order in sandbox mode
  goes through only with Trading ticked, Sign out on `/devices` stops the
  phone within seconds, and turning device sign-in off closes the phone's feed
  and turning it on again lets it carry on without a new approval.
