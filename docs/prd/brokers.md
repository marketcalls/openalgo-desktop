# Brokers and their sessions

OpenAlgo trades through the trader's own broker account. This page covers the
brokers the app knows, the keys each one needs, how the trader signs in to one,
how long that session lasts, and what the app does with the broker's contract
list and request limits. Traders use it once a day at login; API clients and
strategies depend on it all day.

## Scope

In: the broker catalogue, broker keys, sign-in, switching, resume, the daily
boundary, the master contract download, request limits, symbol translation.
Both builds behave the same; on a server the redirect URL uses the trader's own
domain ([Server build](server-build.md)).

Out: prices and the feed ([Market data](market-data.md)), orders
([Orders](orders.md)), and the account's own sign-in and key storage
([Sign-in and security](sign-in-and-security.md)). What each broker was
certified for is in
[broker-certification.md](../release/broker-certification.md).

## Requirements

### The catalogue

- **FR-BRK-01** The app knows 40 brokers, and each has a working adapter and exactly one kind of sign-in: the broker's own website, a form in the app, or the saved keys alone. (`src-tauri/src/brokers/catalog.rs`)
- **FR-BRK-02** `GET /api/broker/list` gives every broker with its name, kind of sign-in, the keys it needs in the broker's own words, and its redirect URL where it has one; the pages keep no list of their own. (`src-tauri/src/services/broker_config_service.rs`)

### Keys

- **FR-BRK-03** The app keeps one set of keys per broker, for as many brokers as the trader likes, and a key left blank on a save keeps the saved value. (`src-tauri/src/services/broker_config_service.rs`)
- **FR-BRK-04** A saved key is never returned in full: a page gets its first and last three characters, or only `***` for a short one. (`src-tauri/src/services/broker_config_service.rs`)
- **FR-BRK-05** A broker's first save is refused, naming what is missing, until every required key is there in the form that broker reads. (`src-tauri/src/services/broker_config_service.rs`)
- **FR-BRK-06** A key that a broker reads as two or three values is asked for one box per value, so no trader types the separator. (`src-tauri/src/brokers/setup_guide.rs`)
- **FR-BRK-07** Saving new keys for the broker that is logged in, or forgetting it, needs a confirmation and ends its session; changing only the redirect URL ends nothing. (`src-tauri/src/services/broker_config_service.rs`)

### Signing in

- **FR-BRK-08** The redirect URL is filled in automatically as `http://127.0.0.1:5000/<broker>/callback`, as on OpenAlgo web; an address the trader types must be a full address ending in `/<broker>/callback`. (`src-tauri/src/services/broker_config_service.rs`)
- **FR-BRK-09** A login that comes back from a broker's website is accepted only for a sign-in this app started for that broker, once, and within 10 minutes. (`src-tauri/src/services/broker_auth_service.rs`)
- **FR-BRK-10** Where a broker does not send the sign-in reference back, only the newest sign-in started from the same browser session within the last 3 minutes is accepted. (`src-tauri/src/db/sqlite/oauth_state.rs`)
- **FR-BRK-11** Where a broker does not send the sign-in reference back, the account that comes back must be the client ID saved with the keys; any other account is refused and nothing is stored. (`src-tauri/src/services/broker_auth_service.rs`)
- **FR-BRK-12** A form broker's card asks only for what that broker's login needs. (`src-tauri/src/brokers/catalog.rs`)
- **FR-BRK-13** A saved-keys broker signs in with one click and no form, and a link to its callback address signs in nothing. (`src-tauri/src/services/broker_auth_service.rs`)
- **FR-BRK-14** A refused login shows the reason on that broker's card; text from the page address is never shown. (`src/pages/BrokerSelect.tsx`)

### One broker at a time

- **FR-BRK-15** One broker is logged in at a time: a completed sign-in ends any other broker's session first, and two that complete together leave one session; a session another broker left stored ends with it. (`src-tauri/src/services/broker_auth_service.rs`)
- **FR-BRK-16** A sign-in to another broker that fails, or is never finished, leaves the logged-in broker connected. (`src-tauri/src/services/broker_auth_service.rs`)
- **FR-BRK-17** A switch is refused, naming what is in the way, while the logged-in broker still has a running Live strategy or OpenScript run, a Live position with a scalping stop or target, an order with an unknown outcome, or an exit still filling. (`src-tauri/src/services/broker_switch.rs`)
- **FR-BRK-18** Orders and positions placed by hand, and sandbox runs, do not stop a switch; the orders and positions stay with the old broker. (`src-tauri/src/services/broker_switch.rs`)
- **FR-BRK-19** When the app cannot tell what still depends on the logged-in broker, the switch is refused. (`src-tauri/src/services/broker_switch.rs`)
- **FR-BRK-20** After a sign-out, a sign-in to another broker is refused while Live automation is still recorded on the first one. (`src-tauri/src/services/broker_switch.rs`)

### The session's day

- **FR-BRK-21** After a restart the day's broker session resumes when the trader signs in to OpenAlgo, but only if the broker still accepts it. A stored session the broker says has ended is ended here too; a timeout, a rate limit or a server error ends nothing. (`src-tauri/src/services/broker_auth_service/resume.rs`)
- **FR-BRK-22** A broker session ends at 03:00 IST; a sign-in made after 03:00 is not ended by a late check. (`src-tauri/src/session/mod.rs`)
- **FR-BRK-23** A crypto broker's session (CoinDCX, Delta Exchange) has no daily boundary. (`src-tauri/src/brokers/catalog.rs`)
- **FR-BRK-24** Logging out ends the broker session even when the database write fails, and a session waiting to be ended is never resumed, across a restart too. (`src-tauri/src/services/broker_auth_service/pending_revoke.rs`)

### Master contract

- **FR-BRK-25** A sign-in downloads the broker's contract list when none is stored for that broker, or the stored one is from an earlier day or from before 08:00 IST; for a crypto broker the day turns at 00:00 UTC (05:30 IST). (`src-tauri/src/services/master_contract_service.rs`)
- **FR-BRK-26** A download that fails, or comes back empty, keeps the symbols already stored. (`src-tauri/src/services/master_contract_service.rs`)
- **FR-BRK-27** Another broker's contract list is never used: until its own is loaded, a session has no symbols. (`src-tauri/src/services/master_contract_service.rs`)
- **FR-BRK-28** A list downloaded before the cutoff is downloaded again at the cutoff while the session lives, without a new login. (`src-tauri/src/services/master_contract_service/cutoff_refresh.rs`)

### Symbols

- **FR-BRK-29** Orders, trades, positions and holdings come back in OpenAlgo symbols, never the broker's trading symbols. (`src-tauri/src/brokers/common/symbols.rs`)
- **FR-BRK-30** Futures and options symbols are built the same way for every broker: underlying, expiry as `DDMMMYY`, strike, then `FUT`, `CE` or `PE`. (`src-tauri/src/brokers/common/master_contract.rs`)

### Request limits

- **FR-BRK-31** A request to a broker waits at most 10 seconds for its turn; one that would wait longer is refused at once, before it is sent, so an order is never left in doubt by the queue. (`src-tauri/src/brokers/common/ratelimit.rs`)
- **FR-BRK-32** Where a broker publishes no order limit, orders have a queue of their own at 10 a second, so quotes and history never hold back an exit. (`src-tauri/src/brokers/common/ratelimit.rs`)
- **FR-BRK-33** Fyers' limits are kept per second, minute and day, for the API plan the trader chose; when the day's data requests are used up, data is refused and orders still go. A chart's history uses at most four fifths of a minute's data requests, so quotes are still read while it loads. (`src-tauri/src/brokers/fyers/ratelimit.rs`)
- **FR-BRK-34** The day's count of Fyers requests survives a restart. (`src-tauri/src/services/request_budget_service.rs`)
- **FR-BRK-35** When Fyers says to slow down, the app waits the full time it names or refuses the request; it never sends early, and an order it turned away is not reported as uncertain. (`src-tauri/src/brokers/fyers/ratelimit.rs`)
- **FR-BRK-36** Nubra's quotes and depth are read for up to 500 symbols in a request, during the session and after it; a symbol Nubra does not know is an error, never a price of 0. An index is found with the symbol list an earlier version downloaded. (`src-tauri/src/brokers/nubra/market_data_v2.rs`)
- **FR-BRK-37** A Nubra history that cannot be read whole is an error, never a chart with days left out. All Nubra charts together, and the open interest of futures, stay within its 60 history requests a minute, those sent again included; one long chart leaves room for the others, and polled quotes leave room for charts. (`src-tauri/src/brokers/nubra/history_v2.rs`)
- **FR-BRK-38** Nubra sends a symbol's live price, volume, day and book apart; each is added to what the others said. What Nubra has not sent is left out, an update older than the last one changes nothing, and a new day or a new connection starts without the values from before it. After a reconnect the market depth waits a few seconds for the new price. The previous close, which the live feed does not carry, is read once a day, again when it was read before the day began, and a read that failed is not repeated for a minute. (`src-tauri/src/brokers/nubra/streaming/stream.rs`)
- **FR-BRK-39** Nubra's live prices and order updates connect only to the address Nubra gives for the session. Without one the session token is sent nowhere and Nubra is asked again; a session Nubra ends, or refuses every time it is asked, stops the feed until the next sign-in, and a single refusal does not. (`src-tauri/src/brokers/nubra/streaming/mod.rs`)
- **FR-BRK-40** A Firstock history that cannot be read whole is an error that says what Firstock answered, never a chart with a gap. Its candles are fitted to the exchange's session, a daily candle carries the date it traded, and a futures or options candle carries the open interest of its last minute. (`src-tauri/src/brokers/firstock/history.rs`)
- **FR-BRK-41** A completed Firstock order whose live update has no fill price takes its price and quantity from the order book, read once; without one there the update goes out as it came. (`src-tauri/src/brokers/firstock/order_stream.rs`)
- **FR-BRK-42** Firstock's shares of every series and its indices have the type `EQ`; a contract list stored by an earlier version is corrected on the first start, without a download. (`src-tauri/src/brokers/firstock/master_contract.rs`)

## Limits and defaults

| What | Value |
| --- | --- |
| Brokers | 40: Indian brokers and two crypto exchanges |
| Sign-in on the broker's website | 18 of them |
| Sign-in with a form | 13 of them |
| Sign-in with the saved keys | 9 of them |
| Time to finish a website sign-in | 10 minutes; 3 minutes where the broker sends no reference back |
| Check of a resumed session | One funds call, up to 15 seconds |
| End of a broker session | 03:00 IST, not for crypto brokers |
| Master contract cutoff | 08:00 IST; 00:00 UTC for crypto brokers |
| Longest wait for a turn at the broker | 10 seconds |
| Order lane without a published limit | 10 orders a second |
| Fyers Standard, market data | 5 a second, 50 a minute, 5,000 a day |
| Fyers Standard, orders and account | 10 a second, 200 a minute, 100,000 a day each |
| Fyers Prime | 10 a second, 500 a minute, 500,000 a day |
| Nubra, history | 60 a minute; a chart waits up to 60 seconds for its turn |
| Firstock, history | One request every 0.35 seconds; 1 to 30 second candles for the last two market days |

The brokers that send no sign-in reference back: Dhan, Flattrade, Shoonya, Zebu,
TradeSmart, Arrow, HDFC Sky, HDFC Securities, Alice Blue, Rupeezy and Nuvama.

The list of every broker with its sign-in and keys is
[broker_inventory.feature](../bdd/broker_inventory.feature).

## Different from OpenAlgo web

- Keys are entered on Broker Configuration, one set per broker; the web reads
  one broker's keys from `.env`.
- Several brokers' keys can be kept, with one broker logged in. Every way of
  ending its session for another broker asks first and is refused while Live
  automation or unsettled orders depend on it.
- A stored session is ended only on the code a broker documents for an ended
  session, which not every adapter knows
  ([architecture](../architecture.md#a-broker-session-that-has-ended)). The web
  also goes by HTTP 401 and by the words of the answer, at every broker.
- A callback without a sign-in reference is accepted only as described above;
  otherwise anyone could slip their own broker session into the app.
- A request whose turn is more than 10 seconds away is refused at once; the web
  bounds that wait only on some servers.
- Orders are paced at 10 a second, apart from data calls, at brokers that
  publish no order limit. The web does not pace them.
- Fyers' limits are counted per category, minute and day; the web paces one lane
  of 8 a second and counts no day.

## Related

- Scenarios: [broker_inventory.feature](../bdd/broker_inventory.feature),
  [broker_sessions.feature](../bdd/broker_sessions.feature)
- For traders: [Broker sign-in](../user/brokers.md)
- For contributors: [Broker integration guide](../broker-integration-guide.md)
- Order results by broker: [order-outcomes.md](../port/order-outcomes.md)
