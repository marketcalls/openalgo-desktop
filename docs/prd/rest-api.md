# REST API

`/api/v1` lets programs outside the app read the account and place orders: the
OpenAlgo Python SDK, TradingView, Amibroker, Chartink, GoCharting, Excel, MCP
clients and a trader's own scripts. They were written for OpenAlgo web and work
here unchanged, because the desktop gives the answers the web gives.

## Scope

In: which paths exist, how a caller proves who it is, the form of answers and
errors, number and date formats, rate limits, and what holds the app to the
web's format. Both builds serve the same API; on a server the address is the
trader's own domain ([Server build](server-build.md)).

Out: what an order does ([Orders](orders.md)), the prices behind the answers
([Market data](market-data.md)), creating and protecting the API key
([Sign-in and security](sign-in-and-security.md)), and Telegram, WhatsApp, Slack
and Discord ([Messaging](messaging.md)). The fields of each endpoint are in the
[API reference](../api/README.md).

## Requirements

### Endpoints

- **FR-API-01** The API serves 72 method and path pairs, each with a known way of proving who calls. (`src-tauri/src/server/api_v1/mod.rs`)
- **FR-API-02** An unknown path or a wrong method answers 404 with `{"status": "error", "message": "Not found"}` and the path; a slash at the end of a path is accepted. (`src-tauri/src/server/envelope.rs`)

### The API key

- **FR-API-03** The key is the `apikey` field of the JSON body, or the `apikey` query value of a GET; a key sent only in the `X-API-KEY` header is answered as missing, except by the Telegram, WhatsApp, Slack and Discord endpoints. (`src-tauri/src/server/api_v1/mod.rs`)
- **FR-API-04** A wrong key never succeeds on any endpoint that takes one: the answer is 403 "Invalid openalgo apikey", or 401 from the option Greeks and the messaging endpoints. (`src-tauri/src/server/api_v1/mod.rs`)
- **FR-API-05** An endpoint that needs the broker gives the same refusal to a right key while no broker is logged in; search, expiry, instruments, charges, the calendar, strategies and stored history need only the key. (`src-tauri/src/server/api_v1/mod.rs`)
- **FR-API-06** The two endpoints without a key, the sector map's fixed lists and Telegram's webhook, give nothing of the account away. (`src-tauri/src/server/api_v1/sector_rotation.rs`)
- **FR-API-07** Until the trader signs in after a start, and after a logout, every endpoint answers 503 with "Sign in to OpenAlgo to use the API". (`src-tauri/src/services/apikey_service.rs`)

### Requests and answers

- **FR-API-08** A request is checked before its key: a missing or misspelt field, or one the endpoint does not know, is refused with status 400 and the web's words; only placing or changing a GTT ignores unknown fields, and saving chart settings stores them. (`src-tauri/src/services/schema.rs`)
- **FR-API-09** Each endpoint keeps the web's form of a field error: an object of fields on reads, the same as one line of text on orders, and "Validation error" with `errors` on options orders. (`src-tauri/src/server/api_v1/mod.rs`)
- **FR-API-10** Broken JSON is a 400, a list where an object belongs or a body that is not JSON a 500, and a body over 1 MiB a 413, each with the web's text. (`src-tauri/src/server/envelope.rs`)
- **FR-API-11** Each endpoint keeps the web's envelope: most put the result in `data`, `optionsymbol`, `optionchain`, `optiongreeks`, `syntheticfuture` and `openposition` are flat, and `multiquotes` uses `results`. (`src-tauri/src/server/envelope.rs`)
- **FR-API-12** An answer from sandbox mode carries `"mode": "analyze"`. (`src-tauri/src/services/account_service.rs`)

### Numbers and dates

- **FR-API-13** A value that is a number on the web is a number here, and one that is text is text: prices and sizes are numbers, live funds are text with two decimals, order ids are text. (`src-tauri/src/services/account_service.rs`)
- **FR-API-14** A crypto size below one, such as 0.33, is sent as it is, never as 0 or rounded. (`src-tauri/src/services/market_data_service.rs`)
- **FR-API-15** Each endpoint keeps the web's date form: `/expiry` as `DD-MMM-YY`, Greeks as `DD-Mon-YYYY`, candles in epoch seconds, holidays and timings in epoch milliseconds, order times as `YYYY-MM-DD HH:MM:SS` in IST. (`src-tauri/src/services/symbol_service.rs`)

### Rate limits

- **FR-API-16** Every endpoint counts its own requests for each caller over a moving window, so ten orders do not use up the ten cancels of the same second. (`src-tauri/src/server/ratelimit/api_limits.rs`)
- **FR-API-17** A request over the limit is refused with status 429 and a body that names the limit, such as `{"message": "10 per 1 second"}`, with no rate-limit headers. (`src-tauri/src/server/ratelimit/api_limits.rs`)

### The contract

- **FR-API-18** Every answer recorded from OpenAlgo web is replayed against the app, and any difference in status, keys or values fails unless it is listed with its reason. (`src-tauri/tests/it/api_v1_contract.rs`)
- **FR-API-19** An endpoint of the web that the app does not serve is named with the reason; today these are the portfolio and SIP backtesters. (`src-tauri/tests/it/api_v1_inventory.rs`)
- **FR-API-20** The analyzer switch is refused to an API client while the account is in Semi-Auto mode, or when that mode cannot be read. (`src-tauri/src/services/analyzer_service.rs`)

## Limits and defaults

| What | Value |
| --- | --- |
| Address | `http://127.0.0.1:5000/api/v1` |
| Method and path pairs | 72, on 69 paths; `sectorrotation` counts with and without its final slash |
| General limit | 100 requests a second for each endpoint |
| Place, modify, cancel, smart, options and GTT orders | 10 a second for each endpoint |
| Cancel all, close position, basket and split orders | 100 a second for each endpoint |
| `optiongreeks`, sector map, Telegram, WhatsApp, Slack, Discord | 30 a minute for each endpoint |
| `telegram/broadcast` | 5 a minute |
| Largest request | 1 MiB |
| Length of `apikey` | 1 to 256 characters |

A request can also be refused with 429 because the broker's own limit leaves no
turn for it within 10 seconds; nothing was sent then
([Brokers](brokers.md)).

## Different from OpenAlgo web

- The backtester endpoints `/portfolio/` and `/sip/` are not served; they need
  the web's Python tools.
- Before the sign-in and after a logout the API answers 503, because the keys
  are locked with the trader's password.
- A failed change or cancel of a sandbox GTT answers its real reason; the web
  answers 500 there.
- A text ticker request with a wrong key answers its error as text with status
  403; the web answers 500.
- Sizes no exchange takes are refused before the broker is called
  ([Orders](orders.md)).

## Related

- Scenarios: [rest_api_inventory.feature](../bdd/rest_api_inventory.feature),
  [core_contract.feature](../bdd/core_contract.feature)
- For API clients: [API reference](../api/README.md),
  [Rate limiting](../api/rate-limiting.md)
- Recorded answers of the web:
  [conventions.md](../../tests/fixtures/web/conventions.md),
  [INDEX.md](../../tests/fixtures/web/INDEX.md)
