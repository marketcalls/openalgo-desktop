# Broker sign-in

OpenAlgo Desktop keeps **one set of keys per broker**, for as many brokers as
you like, and **one broker is logged in at a time**. Two pages handle it:

- **Broker Configuration** (`/broker/config`) is where keys are saved. Open it
  from the Select Broker page, or, while a broker is logged in, from **System**,
  **Profile**, the **Broker** tab.
- **Select Broker** (`/broker`) shows a card per broker, with a badge
  (**Active** for the broker logged in now, **Configured** for one with saved
  keys, **Not Configured** otherwise) and the exchanges it trades. Brokers
  with saved keys are listed first, and the search box filters the cards.

Every broker is set up the same way:

1. Create an API app on your broker's developer portal. If the broker signs
   in on its own website (see below), the portal asks for a redirect URL:
   enter `http://127.0.0.1:5000/<broker>/callback` (for example
   `http://127.0.0.1:5000/upstox/callback`). If you changed the app port in
   Server Settings, use that port instead of 5000. The Broker Configuration
   page shows the exact address to register.
2. In OpenAlgo Desktop open **Broker Configuration** and choose your broker.
   The page shows only the keys that broker needs, labelled the way the
   broker names them (for example **App ID** for Fyers, **SmartAPI Key** for
   Angel One, **UCC** and **Access Token** for Kotak Securities), with a hint
   for each and a short note on how that broker's login works. A key the
   broker reads as two or three values (Dhan's Client ID and API Key) has a
   box for each; fill them all, or leave them all blank to keep the saved
   key. **How to get your <broker> keys** under the note opens the broker's
   setup page on docs.openalgo.in (CoinDCX and Delta Exchange have none
   yet). Enter the keys and choose **Save**.
3. Open **Select Broker** and choose **Login with** on your broker's card.

**Saved keys are never shown again in full.** Once saved, the page shows a
masked value such as `Saved: abc***xyz` (only `***` for a short value), and
the input below it is empty: leave it blank to keep the saved value, or type
a new value to replace it. Choosing another broker in the list clears
whatever you typed, so nothing typed for one broker is saved under another.

**Redirect URL.** For brokers that sign in on their own website, the page
fills in the redirect URL automatically: this app's address, or your Host
Server URL while **Enable Ngrok Tunnel** is on. With the built-in tunnel
that is `https://<your ngrok domain>/<broker>/callback`, the same whether
the tunnel is online or not: register it with your broker, as OpenAlgo web
users do (a sign-in that comes back through the tunnel is passed on to this
computer and finishes as usual), or keep a fixed local address such as
`http://127.0.0.1:5000/<broker>/callback` here. You can type another address; it
must be a full address ending in `/<broker>/callback`. **Use automatic**
goes back to the automatic address (an empty field means automatic too).
The redirect URL is kept with that broker's keys.

**New keys for the broker that is logged in** end its session, because a
session belongs to the keys it signed in with. OpenAlgo asks first, in the
same words as a switch ("Saving new keys for X ends your X session. Open
positions and orders stay with X."), then saves the keys and ends the
session; log in again to use them. Changing only the redirect URL ends
nothing.

**Forget this broker** removes a broker's saved keys from this computer,
after you confirm. Forgetting the broker that is logged in signs you out of
it first; your open positions and orders stay at the broker.

**One account per broker.** OpenAlgo keeps one key set per broker, by
design: several accounts at the same broker are not supported in this
version, and there is no list of them. To use
another account at a broker, enter that account's keys in place of the
saved ones (or choose **Forget this broker** and add them again); the next
login is then checked against the new account.

What happens when you choose **Login with** depends on how your broker signs
in. Brokers fall into three groups.

## Brokers that sign in on their own website

Zerodha, Fyers, Upstox, Dhan, Arrow, Paytm Money, Pocketful, HDFC Sky, HDFC
Securities, IIFL Capital, Alice Blue, CompositEdge, Flattrade, Shoonya,
Zebu, TradeSmart, Rupeezy and Nuvama.

**Login with** takes you to the broker's login page. Log in there, approve
access, and the broker sends you back to OpenAlgo, which finishes the sign-in
and opens the dashboard. If the sign-in fails, you come back to Select Broker
with the reason shown on that broker's card.

- The redirect URL in your broker app must match the one on the Broker
  Configuration page exactly. Upstox in particular refuses a sign-in whose
  redirect URL differs by a single character, including `localhost` in place
  of `127.0.0.1`.
- Always start from **Login with** in OpenAlgo. A sign-in that OpenAlgo did
  not start, or one that has expired, is refused with "This broker sign-in
  was not started from OpenAlgo or has expired". Choose Login with again.
- Finish the broker's login within a few minutes of starting it. Some brokers
  (Dhan, Flattrade, Shoonya, Zebu, TradeSmart, Arrow, HDFC Sky, HDFC
  Securities, Alice Blue, Rupeezy and Nuvama) do not send back OpenAlgo's sign-in reference,
  so for them OpenAlgo accepts only the most recent sign-in started from the
  same window, within three minutes.
- Zerodha needs an active Kite Connect subscription, and Dhan an active Data
  API subscription, for market data.
- Pocketful signs in on its API host, `algo.pocketful.in`. When you create
  the app on the Pocketful API portal, choose **Enter Custom URL** and
  register the redirect URL shown on Broker Configuration: Pocketful's
  default redirect does not send the login back to OpenAlgo. The keys are
  that app's **App ID** and **App Secret**. Pocketful takes only priced
  orders from its API, so OpenAlgo sends a MARKET order as a LIMIT a little
  past the last price and an SL-M as an SL a little past its trigger, and
  refuses one it cannot price.

## Brokers bound to your client ID

For some of the brokers above OpenAlgo checks that the account you log in with
is the account you set up, so that nobody can slip their own session into your
app. These brokers need your client ID:

| Broker | Where the client ID goes |
| --- | --- |
| Dhan, Flattrade | The **Client ID** box, before the app's **API Key** box |
| Shoonya, Zebu | The **User ID** box, before the app's **Client ID** box |
| TradeSmart | The **User ID** box, before the app's **App ID** box |
| Arrow, HDFC Sky, HDFC Securities | The **Client ID** field Broker Configuration shows for these brokers |
| Alice Blue | The **User ID** field Broker Configuration shows for it |
| Rupeezy | The **Client ID** field Broker Configuration shows for it (your Rupeezy client code) |
| Nuvama | The **Account ID** field Broker Configuration shows for it (your Nuvama account ID) |

If the client ID is missing, the sign-in stops and names the field to fill in
on the Broker Configuration page. If you log in to the broker with a
different account, OpenAlgo refuses it and changes nothing: "This sign-in is
for a different account than the one set up in OpenAlgo". To switch to
another account at the same broker, open **Broker Configuration**, save the new
account's keys and client ID in place of the old ones, then log in to the
broker. If that broker is logged in, OpenAlgo asks first: choose **End session
and save**. There is no need to log out: **Logout** ends your whole OpenAlgo
session and turns the API off until you sign in again.

## Brokers that sign in with a form in the app

**Login with** opens a small login card inside OpenAlgo with only the fields
your broker asks for, and a link back to Select Broker. Type them each time
you log in; OpenAlgo uses them for that sign-in only and does not save them.
If the broker refuses, the card shows the reason so you can try again with a
fresh code.

| Broker | What the form asks for |
| --- | --- |
| Angel One | Client ID, PIN, TOTP |
| Kotak Securities | Mobile number, TOTP from the Kotak NEO app, MPIN |
| 5 Paisa | Login email or client ID, PIN, TOTP |
| Firstock | User ID, password, TOTP |
| Motilal Oswal | User ID, password, date of birth, TOTP |
| mStock by Mirae Asset | Password, TOTP |
| Tradejini | CubePlus login PIN, TOTP |
| Sahi | TOTP if your Sahi API key uses TOTP; leave it empty to sign in with the saved key and secret |
| Nubra | The OTP that Nubra texts to your registered mobile when the form opens |
| IndMoney | MPIN and TOTP |
| Definedge | The OTP that Definedge sends to your registered mobile or email when the form opens |
| Groww | TOTP if your Groww API key uses TOTP, or an access token you paste; leave both empty to sign in with the saved API key and secret |

Notes:

- **TOTP** is the 6-digit code from your authenticator app for that broker
  account. Codes change every 30 seconds; if a sign-in fails, wait for the
  next code. Check that your computer's clock is set automatically.
- **5 Paisa**: the first key has a box each for the User Key, the User ID
  and your client code; OpenAlgo joins them the way 5paisa reads them.
- **IndMoney**: the first key is the Client ID shown at indstocks.com, API
  Trading, Access Tokens. Leave the Access Token empty to log in with MPIN and
  TOTP.
- **Samco** signs in with the saved API key and secret on its own **Connect**
  page, which also checks that your computer's internet address matches the
  static IP registered with Samco.
- **Angel One and Tradejini** need no API secret; Broker Configuration does
  not ask for one.
- **Firstock**: 1, 5, 15 and 30 second candles go back two market days. Firstock
  has no 4 hour candles: charts build them from shorter ones, and
  `/api/v1/history` refuses `4h`. Do not add up the volume of 1 second candles: a
  second without a trade repeats the candle before it, volume included. A GTT at
  Firstock is an OCO, a stop-loss and a target together. Firstock does not share
  its list of OCO orders, so the **GTT** tab cannot show them: see them in the
  Firstock app. Keep the trigger ID you get when you place one: the API needs it
  to change or cancel the order.
- **Nubra** replaces its market data service on 31 December 2026. Quotes,
  market depth, charts and live prices need OpenAlgo 1.0.15 or later from that
  day; 1.0.14 and earlier use the old service. An index has no market depth. 1 second candles go back about five trading
  days, 1 minute candles at least a year, and Nubra answers 60 chart requests a
  minute, so a very long chart loads in steps while others wait their turn.

## Brokers that sign in with saved keys

The Symphony XTS brokers (5 Paisa (XTS), JainamXts, Ibulls, IIFL, RMoney,
Wisdom Capital), CoinDCX, Delta Exchange and Dhan (Sandbox) sign in with the keys you saved:
**Login with** signs you in with one click, with nothing to type. For the
XTS brokers (and CompositEdge, which signs in on its own website), also fill
in the **Market Data App Key** and **Market Data Secret Key** on the Broker
Configuration page; they are the market data keys from the same XTS account,
and quotes and the live feed need them.

**RMoney** signs in with the **Interactive App Key** and **Interactive Secret
Key** from your RMoney XTS account; it no longer sends you to RMoney's
website. The Market Data keys must belong to the same RMoney account as the
Interactive keys, or the login is refused. RMoney allows one market data
session per key, so quotes, charts and the live feed share one; RMoney's own
platform or another program signing in with the same Market Data keys ends
it, and OpenAlgo signs in to market data again on its own. Order updates
come over RMoney's live order stream.

**Sahi**: the API key is the key id (`pk_...`) and the API secret the
`sahi_sk_...` secret from Sahi web, Profile, API Dashboard. Approve the key
there once every trading day (Sahi's trading day starts at 06:00) before you
log in, or Sahi refuses the login. Sahi places, changes and cancels orders
only from a static IP registered on your Sahi account, in the same API
Dashboard (one address covers all your keys), so register the internet
address this computer's traffic leaves from. Sahi lists commodity (MCX,
NCOM) contracts but its API does not trade them, so OpenAlgo loads NSE,
BSE, NFO and BFO only.

Delta Exchange is a crypto exchange: its symbols use the `CRYPTO` exchange.
Its live feed carries the last price, open, high, low, close, volume, open
interest and the best bid and ask, like every broker's feed. OpenAlgo does not read Delta's private account
channels (OpenAlgo web opens them but passes nothing on from them).

**CoinDCX** is a crypto exchange too: its symbols use the `CRYPTO` exchange.
Create an API key and secret in your CoinDCX account (Settings, API
Dashboard) and save them on the Broker Configuration page; **Login with**
then signs you in with one click. OpenAlgo trades CoinDCX spot markets
(`BTCINR`, `BTCUSDT`: MARKET and LIMIT orders) and USDT-margined perpetual
futures (`BTCUSDFUT`: MARKET, LIMIT, SL and SL-M), with fractional sizes
such as `0.001`. Options on BTC, ETH, SOL and XAUT (`BTC17DEC2644250CE`)
show quotes, depth, the live feed and mark-price charts, but CoinDCX has no
API for option orders: OpenAlgo refuses them with a note to use the CoinDCX
app or website. Funds are shown in INR (USDT valued at the USDT/INR price).
A spot modify changes the price only. Close All exits futures positions
only; coins you hold on spot are left alone. A smart order on spot counts
all of a coin you hold, whether you name its INR or its USDT market. Your
leverage setting applies when an order opens or adds to a futures position;
an order that reduces or closes one leaves the leverage as it is.

CoinDCX lists open spot orders only one market at a time, so OpenAlgo asks
for the markets you hold and the ones you have traded through it. An open
spot buy you placed in the CoinDCX app may not show. Cancel All tells you
when some of your INR or USDT is still held by orders it cannot see: cancel
those in the CoinDCX app. When CoinDCX limits requests from your computer,
OpenAlgo pauses its calls for a short while and asks you to try again in
about a minute; positions still show then, without a last price.

**Dhan (Sandbox) streams simulated prices, not market prices.** Dhan's
sandbox has no live feed, so OpenAlgo makes one up, exactly as OpenAlgo web
does: each instrument starts at a price worked out from its symbol (for an
option, from the strikes listed for its underlying) and takes a small
random step every second; open, high, low, close, volume, open interest and
the order book are drawn around that price. Charts, the watchlist and
analyzer mode's fills all use these simulated prices. Use the sandbox to try
your setup, your orders and your tools, never to judge a strategy's results.

## Signing in to OpenAlgo, and the daily broker sign-in

Open the app and sign in with your username and password (and the code from
your authenticator app, if you turned on two-factor sign-in). OpenAlgo then
tries to resume your broker session from the same trading day: if the broker
still accepts it, you go straight to the dashboard; otherwise you go to
Select Broker to log in. The master contract (the list of symbols) downloads
after a broker login; the **Master Contract** indicator on the dashboard
shows its progress.

Indian brokers end API sessions every night, so OpenAlgo ends the broker
session at about 03:00 IST, after which you log in again from Select Broker.
A login made after 03:00 IST is kept, even if the computer was asleep at
03:00. Delta Exchange and CoinDCX trade around the clock and their keys do
not expire, so their sessions stay connected across 03:00 IST (feeds,
scalping protection and orders from your trading platforms keep working);
their symbol lists refresh by themselves after 00:00 UTC, when the
exchanges list the new day's contracts. You still sign in to OpenAlgo itself again after 03:00
IST, whichever broker you use.
Logging out of OpenAlgo also ends the broker session and returns you to the
sign-in page.

## Switching brokers

Only one broker is logged in at a time. To switch, choose **Login with** on
another configured broker's card. What happens depends on what is still
running on the broker you are logged in to (X):

| On X | Switching to another broker |
| --- | --- |
| Live strategies or OpenScript runs still running, or Live positions with a scalping stop or target | Refused until you stop the runs and remove the stops and targets. The card names them. |
| Orders whose outcome is not known yet | Refused until they are settled; check the order book at X. |
| Exits that are partly filled | Refused until they finish. |
| Working orders and positions you placed by hand | Allowed after you confirm. They stay at X, and OpenAlgo no longer watches them. |
| Sandbox (analyzer mode) runs | Allowed; they keep running on the next broker's quotes. |

When the switch is allowed, OpenAlgo asks you to confirm first: "Signing in
to Y ends your X session. Open positions and orders stay with X." The X
session ends only when the sign-in to Y completes: if that sign-in fails or
you abandon it, X stays connected. Once it ends, stop-loss and target exits
OpenAlgo places for X stop, and your trading platforms can no longer trade
through it. OpenAlgo enforces all of this itself, not only on this page: a
sign-in that completes always ends any other broker's session, even if two
sign-ins finish at the same moment, and it is refused while X still has
any of the items refused above. The same rule applies to forgetting X and
to saving new keys for X. Without a switch, you can end a broker session
yourself in three ways: log out of OpenAlgo, choose **Forget this broker**, or
save new keys for the broker that is logged in and confirm **End session and
save**.

A second check sits where orders are sent. A Live strategy, an OpenScript
run, scalping protection and an order a Live run queued in the Action Center
each belong to the broker account they were started on. If OpenAlgo is ever
connected to another broker or account while one of them is still open, its
orders are not sent there: the strategy or stop says "This was opened on X
(your client id), but OpenAlgo is signed in to ... now, so the order was not
sent", stays managed, and acts again once you sign in to that account.

A paused OpenScript strategy keeps what it holds at the account it traded
through. Started again on another broker or account, it begins with nothing
there and never counts, cancels or closes the earlier position: its status
and its Stop answer say "This strategy also holds ... through X (your client
id), from an earlier run there." Sign in to X and start and Stop it there to
close that position, or close it at X yourself. A position from before
OpenAlgo recorded the account an order went through is shown the same way,
with "Close it at your broker". An order from that time whose outcome is not
known is listed with the held orders on the Health page: check your broker's
order book, then mark it there.

Some brokers do not name the account when you log in: Paytm Money never
does, and Fyers, Upstox, Zerodha and a few others leave it out when their
reply does not carry it. For those, OpenAlgo knows the account by the keys
you saved for that broker ("Paytm Money (saved keys ...)"). Two logins to
different accounts made with the same saved keys are therefore one account
to OpenAlgo: keep one set of keys per account. Saving other keys for the
broker makes it another account, so what a strategy opened with the old
keys is not managed with the new ones.

Your keys for the broker you leave stay saved, so switching back needs only a
login, not your keys again. No restart is needed.

## Market depth levels

The order book has 5 levels on each side with most brokers (IndMoney sends only
the best bid and ask). Three brokers send more, on NSE and NFO only:

| Broker | Levels | What your account needs | Symbols at once |
| --- | --- | --- | --- |
| Dhan | 20 | Dhan's Data APIs plan | 50 |
| Dhan | 200 | Dhan's Data APIs Pro plan | 3 |
| Upstox | 30 | An Upstox Plus account | 50 |
| Fyers | 50 | Any Fyers API plan | 1 on Standard, 5 on Prime |

Upstox's 30 levels and Dhan's 200 are new in 1.0.15. You do not switch them on:
a program gets them by asking the market data feed for that depth. To look at
them in OpenAlgo, open **System**, **API Key**, **Open Playground**, choose
**WebSocket** and send **Depth 30 Levels** or **Depth 200 Levels**.

- **You may get fewer levels than you asked for**, often without an error: on
  another exchange, on an account without the plan, or past the number of
  symbols. Dhan then sends 20 instead of 200, or 5 instead of 20; Upstox and
  Fyers send 5. Count the levels before a program relies on them.
- **Dhan allows five feed connections for one login** and drops the oldest when
  a sixth opens. OpenAlgo uses up to five itself while three 200-level books
  are open, so close other programs that stream from the same Dhan login.
- What Upstox does on an account without Plus has not been checked on such an
  account. OpenAlgo expects no 30-level book there and falls back to 5.

For programmers: [Depth](../api/websocket-streaming/depth.md#depth-levels-5-20-30-50-and-200).

Sign-in failing? See [Troubleshooting](troubleshooting.md#broker-sign-in-fails).
