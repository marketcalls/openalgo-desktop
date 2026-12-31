# Feed parity: checks that need a live market-hours session

The feed corpus (`src-tauri/tests/fixtures/feed_corpus/`) proves each broker's
frames against OpenAlgo web's own adapter code offline. A few behaviours can
only be confirmed with a real broker login during market hours (09:15 to
15:30 IST, MCX later): what a broker really sends in a case the documentation
leaves open, and timings no offline test can show. This is the list, by
broker, gathered from the 1.0.7 lane reports. Every check is read-only
(subscribe, watch, unsubscribe) unless it says it needs an order.

Use the built-in pages: `/websocket/test` (and `/20`, `/50` for deeper books)
for market data, the Health page for feed state. Note what you see next to
each item; a difference from the expected result is a bug report with the
broker, symbol, time and the frame text.

## All brokers

- One symbol held at LTP, Quote and Depth by one page: each mode updates; a
  field the broker does not send is absent, never 0.
- Subscribe a symbol, then read the subscribe reply: it arrives before the
  first price.
- Pull the network for 30 s and restore it: prices return, and nothing from
  before the outage is shown as current.

## Per broker

- **Zerodha:** CDS prices in rupees (USDINR near 88, not 8,812,340).
- **Angel:** depth circuit limits present.
- **Upstox:** `currentTs` as the timestamp; the closing-auction fields in
  the closing session; a second connection opens past 1,000 symbols. With an
  Upstox Plus account, Depth 30 on NSE and NFO carries 30 levels; without
  Plus, it settles at 5 levels within a few seconds and prices keep coming
  (neither has been seen on a real account, here or on the web).
- **Dhan:** the day close after 15:30; a 20-level book on an illiquid
  contract falls back to 5 levels after 30 s and says `depth_level` 5;
  Depth 5 and Depth 20 on one symbol keep a steady book size each; the
  disconnect frame at logout. With Data APIs Pro, Depth 200 on three symbols
  and a fourth at 20 levels, with prices still streaming (five connections in
  all); without Pro, Depth 200 is served 20 levels at once (reason 806).
- **Dhan (Sandbox):** simulated prices every second on a real sandbox login.
- **Fyers:** circuits and best bid/ask on the HSM feed; TBT 50 beside Depth
  5: the ticker as `token`, the levels present, the book's own feed time.
- **Delta Exchange:** the ticker's best bid/ask and the order book on a live
  perpetual.
- **Nubra (Market Data V2, web openalgo#2928; nothing here was run against
  Nubra by the desktop):** `/userinfo` names both sockets
  (`market_v2_ws_url`, `order_service_ws_url`); prices in rupees and epoch
  milliseconds for an equity, an option, an MCX contract and NIFTY; volume,
  open interest and the day's prices arrive after the price; the previous
  close is there from the first quote or shortly after; the time a daily
  candle carries is the start of its day and changes only then; Nubra sends the
  current values when a channel is subscribed (after a reconnect the first
  Depth message has a price; before the session, whether a candle comes with
  the subscription, and that a close shown then is right after 09:15 too);
  Depth leaves the `candle` channel it also asks for unharmed; NIFTY100LOWVOL30
  and NIFTYLOWVOL50 show their own index. **An order update has not been seen on
  the current order socket by the web or the desktop:** place, change and
  cancel a small order and watch for three updates.
- **Kotak:** a subscribe made during login is sent once; the order socket's
  login fallback after 10 s (needs a session that answers slowly), and which
  of the two `cn` encodings Kotak accepts; the packet's change (`nc`) agrees
  with the price; whether SFeed ever sends zero rows inside its level counts;
  mini (touch line) packets carry the previous close; how long a new client
  waits for its first frame on a quiet instrument.
- **Sahi:** with a sixth streaming app, the 4429 stop and the "close other
  Sahi streaming apps" message, then prices back when an app reconnects; an
  NFO tick carries open interest and the price band, an equity tick leaves
  open interest out; book levels are never padded by Sahi; an index's depth
  tick has no levels; the order stream (needs an order): its frames match
  the order book's rows, the market data stream keeps streaming beside it,
  and after the token expires the reconnect is refused and the stream stops
  until the next login.
- **Groww:** an idle feed stays connected without WebSocket pings; whether a
  price message ever leaves the LTP out; whether a book arrives before the
  first price; books that empty a side; `remaining_quantity` on cancelled
  and rejected orders and whether a MARKET order's row carries a protected
  price (needs an order); the order subjects (needs an order): that Groww
  accepts a second socket token beside the market feed's, which statuses a
  partial fill and a modify push, whether `remainingQty` is left at the
  quantity on a cancel or a rejection, and what unit the push's prices are
  in (neither side reads them while that is unknown).
- **IndMoney:** Depth served from the quote stream (openalgo#2529): the
  option chain streams, and /charts's depth panel shows no book; MCX on
  `MCX:<token>`; the partial-fill codes PF and PFC with `lot` and
  `requested_lot` (the web verified the price feed live, not a partial
  fill); whether the idle price socket is ever closed by IndMoney;
  whether INDstocks' 0 means "unchanged" or is sometimes a real zero (the
  desktop, like the web, reads it as nothing new), and whether equity quotes
  carry `oi: 0`; whether the packet time is a trade time or a send time;
  ticks that name only the bare token; whether the inferred order statuses
  C and J occur, and the order id of an order placed in the INDmoney app
  (needs an order).
- **HDFC Sky / HDFC Securities:** a second connection past 300 symbols (Sky);
  whether an empty book list means unchanged or cleared; how long a new
  client waits for its first frame on a quiet instrument; the trade time
  reads as now in milliseconds; whether LTP-type packets carry a closing
  price; an index packet's packet time; OI and circuit partial packets merge
  without a zero price; switching a symbol between LTP and Quote or Depth
  keeps it streaming; the text of HDFC Securities' token-expiry frame.
- **5paisa:** whether whole prices come as JSON integers; zero prices after a
  reconnect; a market order's price and a cancelled order's reason in polled
  order updates (needs an order).
- **Samco:** the index listing-id lookup at a cold index subscribe; MCX
  order symbols (needs an order).
- **Tradejini:** a live compressed frame; the CDS divisor; the order
  socket's events (needs an order): whether they carry `symId` (without it
  the update takes the symbol of the order's order book row, one book read
  for a new order, where the web sends Tradejini's trading symbol), fill
  fields (`fillQty`, `avgPrice`) and which status words, and that the
  market feed keeps streaming beside it.
- **mStock:** whether full packets carry the trade time in seconds; CDS
  prices; MCX exchange type 5.
- **Motilal:** what the broadcast server does with the logout text frame at
  quit; the OI field for cash scrips.
- **Definedge:** the depth clock format; a refused `ck` sends no order
  subscription.
- **Paytm Money, Pocketful, Arrow, Rupeezy, IIFL Capital:** Pocketful's
  `last_traded_time` epoch and its signed compact change; Paytm's
  concatenated packets; IIFL Capital's OI after a reconnect.
- **Pocketful:** a Depth subscription runs `marketdata` and `full_snapquote`
  on one token (the web's runs `compact_marketdata` beside the snapquote):
  both streams arrive, and Depth keeps the real last price. The order
  socket on the SDKs' address (`/ws/v1/feeds`, `updates` channel): the
  four header bytes before an update's JSON, whether a trade update ever
  comes without its order update, and whether the server answers the
  heartbeat there.
- **Shoonya, Flattrade, Zebu, TradeSmart:** the silence watchdog on a real
  quiet session (no false reconnect after hours); whether frames always
  carry the exchange; real `toi` and `oi` values on an NFO contract; on a
  busy symbol, a new `lp` without `ft` or `ltt` is within about a second of
  the last time sent.
- **Flattrade order stream (web #2507):** an order that fills or is rejected
  while the market data socket is down reaches order-update clients once
  it reconnects (one order-book read after the login answer); an update the
  socket already pushed is not sent twice; past 03:00 IST the feed does not
  reconnect with the old session, and a new login brings both back.
- **XTS (CompositEdge, 5paisa XTS, IBulls, IIFL, Jainam, RMoney, Wisdom):**
  which shape a 1501 has; whether Depth 20 carries 20 levels; whether 1510
  and 1505 arrive unasked; whole prices as JSON integers; compressed binary
  packets on Jainam and RMoney; an unsubscribe the broker answers; a
  reconnect after the server ends the Socket.IO namespace. On 5paisa XTS,
  that the market data token is a JWT whose `userID` claim reads
  `<user id>_<app id>`, so the feed takes the web's path (the desktop's
  fallback for a token without it is a declared deviation,
  `Connector::known_session`), and that history keeps working while the
  feed reconnects (web #2484).
- **Firstock:** its zero and sentinel book slots. On the order-update socket
  (web #3009): the web saw an accepted and a margin-rejected order on
  2026-12-31, not a real fill, so whether a COMPLETE update carries `avgprc`
  and `fillshares`, and how soon the order book has the average price, is still
  open; and whether one message that unsubscribes many instruments ends them
  all.
- **AliceBlue:** a df level sent as 0/0; whether dk/df carry the order
  counts.
