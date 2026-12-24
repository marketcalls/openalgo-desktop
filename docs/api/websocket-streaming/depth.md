# Depth (WebSocket)

Stream the order book as it changes: the quote fields plus bid and ask levels
with their quantities and order counts. Mode 3.

Connecting, authenticating, acknowledgements and errors are described in
[WebSocket Streaming](./README.md).

## WebSocket URL

```
ws://127.0.0.1:8765
```

## WebSocket Request

```json
{
  "action": "subscribe",
  "mode": "Depth",
  "depth": 5,
  "symbols": [
    {"exchange": "NSE", "symbol": "RELIANCE"},
    {"exchange": "NSE", "symbol": "INFY"}
  ]
}
```

`"mode": 3` is the same. `depth` is 5, 20, 30, 50 or 200 and defaults to 5; the
old name `depth_level` is also read. Which levels you can have is under
[Depth levels](#depth-levels-5-20-30-50-and-200).

## Sample Response

Illustrative values:

```json
{
  "type": "market_data",
  "symbol": "RELIANCE",
  "exchange": "NSE",
  "mode": 3,
  "data": {
    "symbol": "RELIANCE",
    "exchange": "NSE",
    "mode": "full",
    "ltp": 1187.75,
    "ltt": 1712572800000,
    "timestamp": 1712572800000,
    "volume": 14414545,
    "last_quantity": 100,
    "average_price": 1182.4,
    "total_buy_quantity": 591351,
    "total_sell_quantity": 835701,
    "open": 1172.0,
    "high": 1196.6,
    "low": 1163.3,
    "close": 1165.7,
    "oi": 0,
    "open_interest": 0,
    "depth": {
      "buy": [
        {"price": 1187.7, "quantity": 886, "orders": 4},
        {"price": 1187.65, "quantity": 212, "orders": 2},
        {"price": 1187.6, "quantity": 351, "orders": 3},
        {"price": 1187.55, "quantity": 343, "orders": 5},
        {"price": 1187.5, "quantity": 399, "orders": 2}
      ],
      "sell": [
        {"price": 1187.8, "quantity": 767, "orders": 3},
        {"price": 1187.85, "quantity": 115, "orders": 1},
        {"price": 1187.9, "quantity": 162, "orders": 2},
        {"price": 1187.95, "quantity": 1121, "orders": 6},
        {"price": 1188.0, "quantity": 430, "orders": 2}
      ]
    }
  },
  "broker": "zerodha"
}
```

## Depth levels: 5, 20, 30, 50 and 200

Five levels are the default. More levels need a broker, and often a plan, that
streams them. Upstox's 30 levels and Dhan's 200 came with 1.0.15.

| Levels | Broker and plan | Exchanges | Symbols at once | How to ask |
|--------|-----------------|-----------|-----------------|------------|
| 5 | Every broker that streams depth. IndMoney sends only the best bid and ask | As the broker allows | The broker's streaming limit | The default |
| 20 | Dhan, Data APIs plan | NSE, NFO | 50 | `"depth": 20`, or `TCS:20` |
| 30 | Upstox, Upstox Plus account | NSE, NFO | 50 per connection | `"depth": 30` |
| 50 | Fyers | NSE, NFO | Standard: 1. Prime: 5 | `"depth": 50`, or `TCS:50` |
| 200 | Dhan, Data APIs Pro plan | NSE, NFO | 3 | `"depth": 200`, or `TCS:200` |

A 200-level request on Dhan:

```json
{
  "action": "subscribe",
  "mode": "Depth",
  "depth": 200,
  "symbols": [
    {"exchange": "NSE", "symbol": "TCS"}
  ]
}
```

You receive the largest level your broker streams that is not more than you
asked for, else its smallest. Upstox is the exception: any depth above 5 gets
its 30 levels.

| Asked for | Fyers on NSE/NFO | Dhan on NSE/NFO | Upstox on NSE/NFO | Others |
|-----------|------------------|-----------------|-------------------|--------|
| 5 | 5 | 5 | 5 | 5 |
| 20 | 5 | 20 | 30 | 5 |
| 30 | 5 | 20 | 30 | 5 |
| 50 | 50 | 20 | 30 | 5 |
| 200 | 50 | 200 | 30 | 5 |

- **When the level is not available**, these three brokers send fewer levels,
  usually not an error. Dhan sends 20 in place of 200 when three symbols
  already have it, when the plan does not include it, or when no book arrives
  for 30 seconds. It sends 5 in place of 20 when no book arrives for 30
  seconds, but a 51st 20-level symbol is refused with an error. Upstox sends 5
  past the 50th symbol, and 5 on an account without Plus. Fyers sends 5 past
  the plan's limit. On other exchanges all three send 5.
- **Another broker may refuse a level it does not have**, with an error for
  that symbol, as on OpenAlgo web.
- **Check what you got.** `depth` in the subscribe acknowledgement is the
  level granted at that moment, and a later fallback on Dhan or Upstox sends
  no new one. Some brokers' acknowledgements name the level asked for rather
  than the level streamed (Zerodha acknowledges 20 and streams 5). Count the
  levels in `depth.buy` and `depth.sell`. The full table is in
  [WebSocket Streaming](./README.md#the-depth-in-the-acknowledgement).
- **A depth in the symbol is a subscription of its own.** It is for programs
  that cannot send `depth`, such as the Python SDK. Ticks arrive under
  `TCS:200`, and you unsubscribe with `TCS:200`. Only Dhan (`:20`, `:200`) and
  Fyers (`:50`) take one.
- **Last price.** A 20, 50 or 200-level book comes apart from the symbol's
  quote, so the first one can arrive before any price and says `ltp` 0. The
  next ones carry the latest quote; no second subscription is needed.
- **Dhan opens at most five feed connections for one login**, and drops the
  oldest past that. The desktop uses one for prices, one for 20 levels and up
  to three for 200 levels, each only while something needs it (the price
  connection stays open). Close other programs that stream from the same Dhan
  login while you use three 200-level books.

Upstox does not say why it will not send 30 levels, so the desktop takes a
connection that closes without a 30-level book for an account without Plus.
That fallback has not been checked on such an account.

## Unsubscribe from Depth

```json
{
  "action": "unsubscribe",
  "mode": "Depth",
  "symbols": [
    {"exchange": "NSE", "symbol": "RELIANCE"}
  ]
}
```

See [Unsubscribe](./README.md#unsubscribe).

## Python SDK Example

```python
from openalgo import api
import time

client = api(
    api_key="<APIKEY>",
    host="http://127.0.0.1:5000",
    ws_url="ws://127.0.0.1:8765"
)

instruments = [
    {"exchange": "NSE", "symbol": "RELIANCE"},
    {"exchange": "NSE", "symbol": "INFY"}
]

def on_depth(data):
    print("Market Depth Update Received:")
    print(data)

client.connect()
client.subscribe_depth(instruments, on_data_received=on_depth)

try:
    time.sleep(60)
finally:
    client.unsubscribe_depth(instruments)
    client.disconnect()
```

### More than 5 levels from the Python SDK

`subscribe_depth()` has no depth argument, so put the level in the symbol:

```python
instruments = [{"exchange": "NSE", "symbol": "TCS:200"}]   # Dhan: ":20" or ":200". Fyers: ":50"
client.subscribe_depth(instruments, on_data_received=on_depth)
```

Upstox takes no depth in the symbol, so its 30 levels need a WebSocket client
that sends `"depth": 30`.

## Message Fields

### Subscribe/Unsubscribe Message

| Field | Type | Description |
|-------|------|-------------|
| action | string | `subscribe` or `unsubscribe` |
| mode | integer or string | `3` or `Depth` in any case |
| depth | integer | Levels wanted, default 5; see [Depth levels](#depth-levels-5-20-30-50-and-200) |
| symbols | array | Symbol objects. A single `symbol` and `exchange` at the top level also works. |
| request_id | any | Optional, echoed in the acknowledgement |

### Market Data Message

| Field | Type | Description |
|-------|------|-------------|
| type | string | Always `market_data` |
| symbol | string | Symbol |
| exchange | string | Exchange code |
| mode | integer | `3` |
| data | object | Depth data |
| broker | string | The broker that sent the book |

### Data Object

Every field of the [Quote data](./quote.md#data-object-equities-futures-and-options),
with `mode` set to `full`, and:

| Field | Type | Description |
|-------|------|-------------|
| oi, open_interest | number | Open interest under both names; 0 when the broker sends none, left out when its feed does not carry OI |
| depth | object | The book: `buy` and `sell` arrays |

Your broker's own names for `last_quantity`, `average_price` and the change
fields are sent too, as listed on the [Quote](./quote.md#your-brokers-own-field-names)
page.

### Depth Object

| Field | Type | Description |
|-------|------|-------------|
| buy | array | Bid levels, best price first |
| sell | array | Ask levels, best price first |

### Buy/Sell Level Object

| Field | Type | Description |
|-------|------|-------------|
| price | number | Price level |
| quantity | number | Quantity at this level |
| orders | number | Number of orders at this level; 0 when the broker does not send it |

## Notes

- An index has no order book: in Depth mode its frames carry the index quote
  fields and no `depth`.
- A quote field the broker's feed does not carry is left out here too, as on
  the [Quote](./quote.md#data-object-equities-futures-and-options) page. A
  book that arrives before the symbol's first quote (a 50-level Fyers or a
  20 or 200-level Dhan book can) carries `ltp`, `timestamp`, the totals and the
  levels only; the next one carries the quote. **`ltp` 0 means that no price is
  known yet**, not a price of 0. For most brokers it is gone with the first
  quote. Nubra sends the book and the price apart, so a contract that has not
  traded says `ltp` 0 in every frame until its first trade.
- With the market closed, the levels are `{"price": 0.0, "quantity": 0,
  "orders": 0}`.
- `data.mode` is `full` for every broker, as OpenAlgo web's Zerodha frames
  say. OpenAlgo web passes on its broker adapter's own label here, and some
  adapters send a number. Read the numeric top-level `mode` (3) to tell the
  modes apart.
- `ltt` is always epoch milliseconds. OpenAlgo web's Zerodha depth frames
  carried the exchange's last trade time in seconds.
- OpenAlgo web's documentation names the depth fields `ltq`, `totalbuyqty` and
  `totalsellqty`. The frames of both OpenAlgo web (with Zerodha) and the
  desktop use `last_quantity`, `total_buy_quantity` and `total_sell_quantity`.
- A Depth subscription also sends the symbol's Quote and LTP frames if the
  same connection holds those modes.

## Related

- [LTP WebSocket](./ltp.md) - smallest frames
- [Quote WebSocket](./quote.md) - OHLC and volume
- [Depth](../market-data/depth.md) - one five-level snapshot over REST

---

**Back to**: [API Documentation](../README.md)
