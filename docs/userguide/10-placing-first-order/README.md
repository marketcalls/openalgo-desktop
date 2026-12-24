# 10 - Placing Your First Order

## Introduction

This chapter places your first order, first in analyzer mode (the sandbox),
where nothing reaches your broker, then live. You can place an order three
ways: from the **Playground**, from a trading screen, or from your own code.

## Before you begin

- [ ] OpenAlgo Desktop is open and you are signed in.
- [ ] Your broker is logged in (its name shows at the left of the strip along
      the bottom).
- [ ] The dashboard shows **Master Contract: Ready**.
- [ ] You know the order basics ([chapter 03](../03-key-concepts/README.md),
      [chapter 11](../11-order-types/README.md)).

## Step 1: Switch to analyzer mode

1. Choose the mode switch: the button beside the **Live** badge at the top
   right. (On a phone: **Menu**, **Switch to Analyze mode**.)
2. The badge reads **Analyze**, the window turns petrol blue, and a striped
   tape runs along the top edge. A toast says "Switched to Analyze mode", then
   reminds you that analyzer mode is for testing. If the badge still reads
   **Live**, stop: your next order is real.
3. Every order now goes to the sandbox, which starts with 1 crore of
   simulated capital and fills from your broker's live prices.

The switch applies to everything at once: the app, the API, webhooks and AI
clients. See [chapter 15](../15-analyzer-mode/README.md).

## Method 1: The Playground

The Playground sends API requests from inside the app, with your API key
already filled in.

1. Open **System**, **API Key** in the side menu, then choose **Open
   Playground**.
2. In the list of endpoints at the left, under **orders**, choose
   **PlaceOrder**.
3. The request body appears with your key in `apikey`. Edit it:

   ```json
   {
     "apikey": "<APIKEY>",
     "strategy": "MyFirstOrder",
     "exchange": "NSE",
     "symbol": "SBIN",
     "action": "BUY",
     "product": "MIS",
     "pricetype": "MARKET",
     "quantity": "1",
     "price": "0",
     "trigger_price": "0",
     "disclosed_quantity": "0"
   }
   ```

   | Field | Value | Meaning |
   | --- | --- | --- |
   | `strategy` | `MyFirstOrder` | A label that shows in the logs |
   | `exchange` | `NSE` | National Stock Exchange, equity |
   | `symbol` | `SBIN` | State Bank of India |
   | `action` | `BUY` | Buy |
   | `product` | `MIS` | Intraday: squared off automatically near the close |
   | `pricetype` | `MARKET` | At the market price |
   | `quantity` | `1` | One share |

4. Choose **Send**.
5. The response appears on the right:

   ```json
   {
     "mode": "analyze",
     "orderid": "26100376733573",
     "status": "success"
   }
   ```

   `"mode": "analyze"` confirms the order went to the sandbox. (A live order's
   answer has no `mode` field.)

### Step 2: Check the order

1. **Orderbook**: the order is listed. A market order in the sandbox shows
   **complete** once it fills at the live price.
2. **Tradebook**: the fill, with its price.
3. **Positions**: a new SBIN MIS position of 1, with live P&L.
4. **Dashboard**: the sandbox funds show the margin used.
5. **System**, **Logs**, then **Sandbox Logs**: the request and the answer.

The Playground has no side menu: choose **Dashboard** at its top left first.
The first three pages are under **Books**.

Congratulations: you have placed your first order.

## Method 2: From a trading screen

Several screens have an order ticket built in. Each one sends the same order
the API would, so analyzer mode applies here too.

| Screen | Where |
| --- | --- |
| Charting terminal | **Terminals**, **Trading**: buy and sell from the chart, with the books in the dock below it ([chapter 32](../32-charting-terminal/README.md)) |
| Option chain | **Tools**, **Option Chain**: buy or sell any strike |
| Holdings | **Books**, **Holdings**: **Add** and **Exit** on each row |
| Scalping | **Terminals**, **Scalping**: orders from the keyboard ([guide](../../scalping.md)) |

**On Scalping, a key can be an order.** With **One-Click** on, an arrow key you
press alone, with no list, field or dialog in use, sends a market order at once.
**F6** closes all the scalping positions and **F7** cancels all open orders,
even with One-Click off and even while you type.

## Method 3: From your own code

### curl

```bash
curl -X POST http://127.0.0.1:5000/api/v1/placeorder \
  -H "Content-Type: application/json" \
  -d '{
    "apikey": "<APIKEY>",
    "strategy": "CurlTest",
    "exchange": "NSE",
    "symbol": "SBIN",
    "action": "BUY",
    "quantity": 1,
    "pricetype": "MARKET",
    "product": "MIS"
  }'
```

### Python SDK

```python
from openalgo import api

client = api(
    api_key="<APIKEY>",
    host="http://127.0.0.1:5000",
)

response = client.placeorder(
    strategy="PythonTest",
    symbol="SBIN",
    action="BUY",
    exchange="NSE",
    price_type="MARKET",
    product="MIS",
    quantity=1,
)
print(response)
# {'mode': 'analyze', 'orderid': '...', 'status': 'success'}
```

Install the SDK with `pip install openalgo`. If you changed the **App port** in
Server Settings, use it in `host`.

## Understanding the answer

### Success

```json
{"mode": "analyze", "orderid": "26100376733573", "status": "success"}
```

| Field | Meaning |
| --- | --- |
| `status` | `success`: the order was accepted |
| `orderid` | The order's id: the broker's id live, a 14-digit sandbox id in analyzer mode |
| `mode` | `analyze` in analyzer mode; absent live |

"Accepted" is not "filled". A limit order can be accepted and stay open; check
the order book.

### Errors

```json
{"message": "Symbol NOTASYMBOL not found on NSE", "mode": "analyze", "status": "error"}
```

| Message | Cause | Fix |
| --- | --- | --- |
| `Symbol X not found on NSE` (live: `Symbol X was not found on NSE. ...`) | Wrong symbol or exchange, or the master contract is not loaded | Find the symbol in **Data**, **Search**; wait for **Master Contract: Ready** |
| `{'strategy': ['Missing data for required field.']}` | A required field is missing | Add the field named |
| `Invalid openalgo apikey` | No broker is logged in (the broker session ends every day at about 03:00 IST for most brokers), or the key is wrong or was regenerated | Log in to your broker first. If one is logged in, copy the key again from the API Key page |
| `Sign in to OpenAlgo to use the API. ...` | OpenAlgo was restarted or you logged out | Sign in to OpenAlgo |

These come from analyzer mode only:

| Message | Cause | Fix |
| --- | --- | --- |
| `Quantity must be in multiples of lot size 65` | F&O quantity is not a whole number of lots | Use a multiple of the lot size (Search shows it) |
| `LIMIT orders require price` | A LIMIT order with no price, or price 0 | Set `price` |
| `SL orders require trigger_price` | An SL order with no trigger, or trigger 0 | Set `trigger_price` |
| `Cannot sell X in CNC. ...` | Selling shares you do not hold as delivery | Check **Books**, **Holdings**, or use `MIS` |
| `Insufficient funds. Required: ...` | Not enough sandbox funds for the margin | Reduce the quantity, or close positions that hold margin |

The lot size in the first row is an example: lot sizes change; check yours.

**Live, do not count on OpenAlgo to catch these.** It does not check your
holdings or your funds, and it checks the lot size and the trigger price only
for some brokers. A price you leave out goes to your broker as 0. Your broker
decides, and its refusals (margin, market closed, a blocked instrument, a wrong
lot) come back in the broker's words. So a program that trades live must always
send `price` for LIMIT and SL orders, and `trigger_price` for SL and SL-M
orders.

## Practice exercises (analyzer mode)

1. **Market buy**: `BUY 1 SBIN MARKET MIS`. Check the order book and positions.
2. **Limit buy below the market**: `BUY 1 SBIN LIMIT MIS` with `price` well
   below the current price. It stays **open**. Cancel it from the order book.
3. **Sell to close**: `SELL 1 SBIN MARKET MIS`. The position goes to 0 with a
   realized P&L.
4. **Close from Positions**: open a position, then use the close button on its
   row.

## Going live

1. Switch the mode back: the badge reads **Live** and the striped tape is gone.
2. Check the broker's name and that the dashboard shows your real funds.
3. Start with the smallest quantity.
4. Place the order the same way.
5. Check the order book here **and** in your broker's own app or terminal.

## Order checklist

| Check | Why |
| --- | --- |
| Live or Analyze badge | Live sends real orders |
| Symbol and exchange | `SBIN` on `NSE`, options on `NFO` |
| Quantity and lot size | F&O must be whole lots |
| Product | MIS for intraday, CNC for delivery, NRML for F&O overnight |
| Price type | MARKET fills now; LIMIT may wait |
| Strategy name | Helps you read the logs |

## Common first-order mistakes

- **Wrong exchange**: options on `NSE` instead of `NFO`.
- **Wrong lot size**: `quantity` must be a multiple of the lot size for F&O.
- **CNC for F&O**: use `NRML` (or `MIS`) for futures and options.
- **Forgetting the mode**: check the badge before every session.
- **Master contract not ready**: wait for "Ready" after the broker login.

---

**Previous**: [09 - API key management](../09-api-key-management/README.md)

**Next**: [11 - Order types](../11-order-types/README.md)
