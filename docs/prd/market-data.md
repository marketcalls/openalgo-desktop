# Symbols, prices and the WebSocket feed

Everything a trader, a tool page, a strategy or an API client needs to know
what an instrument is and what it trades at: the symbol master of the
connected broker, quotes, market depth, candles, the market calendar, and the
live feed on port 8765. Every other area of the app reads its prices from
here.

## Scope

In scope, in the desktop app and the server build alike:

- symbol search, the symbol master, expiries, lot sizes and freeze limits
- quotes, multi-quotes, depth, history, intervals, ticker, holidays and
  timings under `/api/v1`
- the WebSocket feed: signing in, subscribing, price and order frames, limits,
  closes and reconnects

Out of scope: what each broker's adapter can do ([brokers.md](brokers.md)),
the REST envelope and rate limits ([rest-api.md](rest-api.md)), expiry-day
Greeks and the tool pages
([options-and-analysis-tools.md](options-and-analysis-tools.md)) and stored
candles ([historify.md](historify.md)).

## Requirements

### Symbol master

- **FR-MKT-01** At broker login the symbol master is downloaded when it was never downloaded, belongs to another broker, or dates from before today's 08:00 IST (00:00 UTC for a crypto broker); otherwise the stored one is used. (`src-tauri/src/services/master_contract_service.rs`)
- **FR-MKT-02** A broker session that runs across the cut-off refreshes its master once, also when the computer slept through it. (`src-tauri/src/services/master_contract_service/cutoff_refresh.rs`)
- **FR-MKT-03** A download that fails, or returns no rows, leaves the symbols of the last good download in place and usable. (`src-tauri/src/services/master_contract_service.rs`)
- **FR-MKT-04** One broker's symbols are never served to a session of another broker. (`src-tauri/src/services/master_contract_service.rs`)

### Search and symbol details

- **FR-MKT-05** A search needs every word to match the symbol, broker symbol, name, token or strike; exact matches come first, then prefixes, then the rest, 500 at most. (`src-tauri/src/services/symbol_service.rs`)
- **FR-MKT-06** The underlying of a futures or options contract is read from the OpenAlgo symbol, never from the broker's name column, so every broker's master gives the same underlyings and calendars. (`src-tauri/src/brokers/common/underlying.rs`)
- **FR-MKT-07** The instrument list is served as JSON or CSV with the web's columns, lot sizes and tick sizes included. (`src-tauri/src/services/symbol_service.rs`)
- **FR-MKT-08** Freeze limits come from the NSE table shipped with the app, and an entry the trader made on the Freeze Quantities page comes before it. (`src-tauri/src/services/symbol_service.rs`)

### Expiries

- **FR-MKT-09** The expiry lists of the pages drop a contract at its venue's close on expiry day: 15:30 IST for index contracts, 15:45 for stock contracts on NFO and BFO, 12:30 for currency, 23:55 for MCX and NCO (the latest their evening session ends, so a contract that still trades is never dropped), and the broker's own hour for crypto. (`src-tauri/src/services/options_service/mod.rs`)
- **FR-MKT-10** `/api/v1/expiry` lists dates from today on, earliest first, and keeps an expiry for the whole of its last day, as the web does. (`src-tauri/src/services/symbol_service.rs`)
- **FR-MKT-11** An index contract stops trading at 15:30 IST on its own expiry day; later expiries and stock contracts trade to the F&O close of 15:45. (`src-tauri/src/services/contract_session.rs`)

### Quotes, depth and history

- **FR-MKT-12** Quotes, depth and history always come from the connected broker, in sandbox mode too. (`src-tauri/src/services/market_data_service.rs`)
- **FR-MKT-13** A multi-quote answers each symbol on its own: an unknown one carries its error beside the prices of the others, and the request fails only when none is known. (`src-tauri/src/services/market_data_service.rs`)
- **FR-MKT-14** REST depth has five levels a side, filled with zeros where the book is shorter. (`src-tauri/src/services/market_data_service.rs`)
- **FR-MKT-15** History holds only bars of the exchange's session, special sessions included: a bar the broker appends after the close is left out. (`src-tauri/src/services/market_data_service.rs`)
- **FR-MKT-47** Every candle a broker known to send broken ones answers with can be drawn: the high and low are widened to cover the open and close, which stay as the broker sent them, and a candle with a missing price is left out. (`src-tauri/src/brokers/common/history.rs`)
- **FR-MKT-16** History with `source` set to `db` is read from Historify and needs no broker session. (`src-tauri/src/services/market_data_service.rs`)
- **FR-MKT-17** The intervals answer names exactly the bar sizes the connected broker serves, grouped into seconds, minutes, hours, days, weeks and months. (`src-tauri/src/services/market_data_service.rs`)

### Market calendar

- **FR-MKT-18** Holidays and timings are answered without a broker session for any date from 2020-01-01 to 2050-12-31, special sessions such as Muhurat trading included. A holiday that leaves NSE open closes only the exchanges it names. (`src-tauri/src/db/sqlite/market_calendar.rs`)
- **FR-MKT-19** A holiday or timing the trader changes takes effect at once in the API and in every session clock, and what the trader edited, entered or deleted survives an update of the app. (`src-tauri/src/services/market_calendar_service.rs`)
- **FR-MKT-20** Market days are India's days whatever the computer's time zone. (`src-tauri/src/services/market_calendar_service.rs`)

### Signing in to the feed

- **FR-MKT-21** A feed client signs in with the OpenAlgo API key; one that does not within 15 seconds is closed with 4401. (`src-tauri/src/feed/server/mod.rs`)
- **FR-MKT-22** Clients are closed with 4401 when what they signed in with ends: the API key is regenerated, or the broker session starts or ends. (`src-tauri/src/feed/server/mod.rs`)
- **FR-MKT-48** An open page goes on with its live prices after a new API key or a broker login: it signs in again with the key of today and asks for the same symbols. It does not try again where signing in again would not help, nor after it let go of the feed itself. (`src/lib/MarketDataManager.ts`, `src/lib/feedSignIn.ts`)
- **FR-MKT-23** Wrong keys sent to the feed count against the caller's failure budget as they do for the REST API, and a valid key is never refused for them. (`src-tauri/src/feed/auth.rs`)
- **FR-MKT-24** While OpenAlgo is locked the feed refuses every sign-in and says to sign in to OpenAlgo; the key is not checked and nothing is counted. (`src-tauri/src/feed/auth.rs`)
- **FR-MKT-25** A web page from another site cannot open the feed: the handshake is refused with HTTP 403. (`src-tauri/src/feed/server/mod.rs`)
- **FR-MKT-26** A phone signs in with its access token, may do only what its permissions allow, and is closed with 4403 when it is signed out or device sign-in is turned off. (`src-tauri/src/device_auth/socket.rs`)

### Subscribing

- **FR-MKT-27** A client subscribes in LTP (1), Quote (2) or Depth (3) mode; the answer says per instrument whether it was taken, and why not. (`src-tauri/src/feed/server/session.rs`)
- **FR-MKT-28** A subscribe is acknowledged only when the broker's feed took it; what the broker refuses is that instrument's error, not a silent gap. (`src-tauri/src/feed/bridge/apply.rs`)
- **FR-MKT-29** The answer to a subscribe reaches the client before that instrument's first price. (`src-tauri/src/feed/server/session.rs`)
- **FR-MKT-30** Any whole number is taken as a depth; a client gets books at the level its broker streams, and a level the broker refuses is refused in the broker's words. (`src-tauri/src/feed/refusals.rs`)
- **FR-MKT-31** One broker subscription serves every client of an instrument and is released with the last of them. (`src-tauri/src/feed/bridge.rs`)
- **FR-MKT-32** Order updates go only to clients that asked for them with `subscribe_orders`. (`src-tauri/src/feed/orders.rs`)

### What a price frame carries

- **FR-MKT-33** A frame leaves out every field the broker did not send, and sends a zero only when the broker's value is zero. (`src-tauri/src/feed/protocol/market.rs`)
- **FR-MKT-34** A packet that repeats only some fields changes only those; the others keep their last value of that broker connection. (`src-tauri/src/feed/bridge/snapshot.rs`)
- **FR-MKT-35** A packet without a traded price is not sent on; its fields wait for the next price. (`src-tauri/src/feed/bridge.rs`)
- **FR-MKT-36** A client holding several modes of one instrument gets one frame per tick for each mode the packet fills. (`src-tauri/src/feed/registry.rs`)

### When a session ends

- **FR-MKT-37** Nothing from before a broker reconnect or a new session is shown as current: every field is unknown again until the new connection sends it. (`src-tauri/src/feed/bridge/snapshot.rs`)
- **FR-MKT-38** The app's pages merge prices only within one feed session, and drop an old book when a new session starts. (`src/lib/MarketDataManager.ts`, `src/lib/feedSignIn.ts`)
- **FR-MKT-39** The broker feed reconnects by itself, waiting 500 ms and then longer up to 30 seconds, and subscribes everything again; a feed silent for 90 seconds is treated as broken. (`src-tauri/src/websocket/manager.rs`)
- **FR-MKT-40** When the broker refuses the login, the feed stops trying and asks the trader to log in to the broker again. (`src-tauri/src/websocket/manager.rs`)
- **FR-MKT-41** When the app's own pages cannot reach the feed three times in a row, they poll quotes every 5 seconds until it is back. (`src/lib/MarketDataManager.ts`, `src/lib/feedSignIn.ts`)
- **FR-MKT-42** Where the broker streams no depth for an instrument, the app's pages get its quote instead and know that depth is not available. (`src/lib/depthFallback.ts`)

### Staying up under load

- **FR-MKT-43** A client that reads slowly gets the latest price of each instrument, never a growing backlog, and is closed with 1008 when it stops reading its answers. (`src-tauri/src/feed/outbox.rs`)
- **FR-MKT-44** Callers who never sign in wait in a room of their own and keep no signed-in client and no page of this computer out. (`src-tauri/src/feed/server/waiting.rs`)
- **FR-MKT-45** A client that floods the feed with messages is closed with 1008, and one that sends a message over 1 MiB with 1009. (`src-tauri/src/feed/server/budget.rs`)
- **FR-MKT-46** When port 8765 is taken the Health page says so, and the feed starts by itself once the port is free. (`src-tauri/src/feed/mod.rs`)

## Limits and defaults

| What | Value | Read from |
| --- | --- | --- |
| Search results | 500 | `src-tauri/src/services/symbol_service.rs` |
| Ticker range | 30 days intraday, 10 years daily and longer | `src-tauri/src/services/market_data_service.rs` |
| Regular hours, NSE and BSE | 09:15 to 15:30 IST | `src-tauri/src/db/sqlite/market_calendar.rs` |
| Regular hours, NFO and BFO | 09:15 to 15:45 IST | same |
| Regular hours, CDS and BCD | 09:00 to 17:00 IST | same |
| Regular hours, MCX and NCO | 09:00 to 23:55 IST | same |
| Crypto | 00:00 to 23:59:59 IST | same |
| Feed address | `127.0.0.1:8765`, changed on the Server page | `src-tauri/src/config.rs` |
| Sign-in window | 15 s | `src-tauri/src/feed/server/mod.rs` |
| Ping | every 20 s; closed after 40 s without an answer | same |
| Signed-in clients | 64 from this computer, 256 from elsewhere | same |
| Not signed in yet, from elsewhere | 64, of which 16 per address | `src-tauri/src/feed/server/waiting.rs` |
| Connections per network address | 32 | `src-tauri/src/feed/server/mod.rs` |
| Instruments per client | 3,000 | same |
| Largest message | 1 MiB | same |
| Messages from one client | 6,000 at once, 1,000 a second after that | `src-tauri/src/feed/server/budget.rs` |
| Wait for the broker's answer to a subscribe | 60 s | `src-tauri/src/feed/server/mod.rs` |
| Instruments of one broker session | 1,000 a connection on up to 3 connections, less where the broker allows less | `src-tauri/src/services/broker_runtime/limits.rs` |
| Broker reconnect wait | 500 ms growing to 30 s | `src-tauri/src/websocket/manager.rs` |

Close codes: 4401 sign-in missing, ended or refused too often; 4403 a phone
signed out, switched off or locked out; 1001 the app stops or the port
changes; 1008 too many messages or too slow; 1009 message too big; 1012 a
phone whose broker session changed; 1013 no room.

## Different from OpenAlgo web

- A deep-book client never gets the main feed's five levels in between its 20
  or 50 levels, and a five-level client never a deeper book: the web sends
  every book of a symbol to every depth client.
- Short books are not padded with empty levels on the feed; some web adapters
  add levels the broker never sent.
- A subscribe the broker refuses after taking the message is reported as that
  instrument's error; the web acknowledges it.
- Where a broker allows fewer instruments or connections than the web's pool
  uses, the lower limit holds, because one connection too many evicts another
  (`src-tauri/src/services/broker_runtime/limits.rs`).
- Prices are pushed on port 8765 only. Socket.IO carries events, never
  prices.

## Related

- Scenarios: [market_data.feature](../bdd/market_data.feature),
  [websocket_feed.feature](../bdd/websocket_feed.feature)
- API reference: [docs/api/market-data](../api/market-data/quotes.md),
  [docs/api/websocket-streaming](../api/websocket-streaming/README.md)
- How it is built: [websocket-architecture.md](../websocket-architecture.md),
  [market-data-frames.md](../port/market-data-frames.md)
