# Crypto orders and RMoney bars, eleven fixes to carry to OpenAlgo web (2026-12-22)

The pre-release review of the desktop's 1.0.14 read its CoinDCX and RMoney
ports against the web's own code. The defects below are in both; the desktop
fixed its side. They were found by reading the code and CoinDCX's public API
documentation: nothing was tried on a signed-in account. Line numbers are
from the web at d7bde7b91.

## Orders (`broker/coindcx`)

1. **An order may be placed twice.** `_is_limited` (`api/client.py:51`)
   takes a 403 or 503 web page for a rate limit, and the request is sent
   again, an order create included. A 503 does not say that the order was
   not taken. Send an order again only after a plain 429, and treat any 5xx
   as "not known": the order book has to answer it.
2. **A cancelled order reads as filled.** `mapping/order_data.py:96-102`
   works the fill out as `total_quantity - remaining_quantity`. After a
   cancel nothing remains and the rest is in `cancelled_quantity`, so a buy
   of 5 cancelled unfilled shows 5 filled. Take `cancelled_quantity` off too.
3. **A repeated smart order buys every time.** `_spot_market_for_coin`
   (`api/order_api.py:297`) books a coin under its INR market, and
   `get_open_position` (`:401`) looks for the market the order names. A
   target of 0.01 on `BTCUSDT` always finds 0. Judge a spot target on the
   coin's balance.
4. **Open spot buys are lost.** The markets traded are remembered in memory
   only (`:40`) and only after a success. A buy locks INR or USDT, not the
   coin, so after a restart, or when its answer was lost, the order is in
   neither the order book nor Cancel All, which reports success. Remember the
   market before sending, on disk, and say so when locked INR or USDT shows
   an order that cannot be listed.
5. **An exit can be refused for its leverage.** `place_order_api` (`:501`)
   sets the leverage and sends it on every futures order, also after CoinDCX
   refused the change and on an order that closes. CoinDCX refuses an order
   whose leverage is not the position's, so the position cannot be closed
   from OpenAlgo. Leave it out in both cases.
6. **An open order vanishes at midnight.** `_futures_orders` keeps today's
   orders, though a futures order stays until it fills or is cancelled. The
   same filter is in `broker/deltaexchange/api/order_api.py:192`. Keep every
   open order, whatever its day.
7. **More ids than CoinDCX takes.** `_spot_orders_by_ids` (`:188`) asks
   `status_multiple` for 50 orders at a time; the documentation allows 10.

## Prices, bars and times

8. **CoinDCX options expire at 13:30 IST**, all of them, as the web's own
   `docs/prompt/crypto-symbol-format.md` says. `option_greeks_service.py:103`
   uses Delta Exchange's 17:30, and 21:30 for XAUT, for the whole `CRYPTO`
   exchange, so on the last day the Greeks count four to eight hours too
   many. The time belongs to the broker.
9. **An emptied book keeps its best bid and ask.** `_on_depth`
   (`streaming/coindcx_adapter.py:449-452`) sets them only from a side that
   has levels, so the frame of an emptied side still offers the last price.
10. **A forming RMoney bar can replace a finished one.**
    `broker/rmoney/api/data.py:137` takes any bar stamped at second 59 for a
    finished one. A five-minute bar from 10:15 whose last trade came at
    10:17:59 is then labelled 10:10. A finished bar's stamp plus one second
    is a multiple of the interval; ask for that.
11. **A position cannot be read while the price host is limited.** Funds and
    the position book fail with the prices, though the sizes are known. Show
    them without a last price. (The web's close reads no prices and works.)
