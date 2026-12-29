# Four open OpenAlgo web pull requests of 29 December (1.0.16)

These four fixes were **open on the web on 29 December 2026**, with web `main`
at `d043002c9`: none of them was merged. The desktop had the same faults, so it
fixes them ahead of the web. The checkpoint line of [README.md](README.md) does
not move. When a sync reaches their merge commits, compare the merged form with
what is here.

| Web pull request, at | The fault | On the desktop |
| --- | --- | --- |
| [#2975](https://github.com/marketcalls/openalgo/pull/2975), `8ae745285` | A SINGLE GTT at MARKET got its limit from the last price of the day it was set. A buy above the price went out with a limit below its trigger, and did not fill | Carried for Zerodha, Angel One, and Fyers on BFO, for a new GTT and for a change: the limit goes around the trigger (`GttRequest::single_trigger`). Angel One and Fyers are not asked for a quote any more |
| [#2973](https://github.com/marketcalls/openalgo/pull/2973), `5ca2bed1e` | `optionsmultiorder` sells its SELL legs also after a BUY leg was refused | Carried with today's answer: HTTP 200 and `status: success`, and the row of a SELL that was held back is an `error` that says why. The web's branch has a status `skipped` and the codes 207 and 422. This replaces the maintainer's decision of 23 October ([order outcomes](../port/order-outcomes.md)) |
| [#2982](https://github.com/marketcalls/openalgo/pull/2982), `7f9d47b76` | Fyers sends no quotes for a frame that asks for quotes and depth together, so a symbol opened in Depth had no last price | Carried: quotes first, the depth in frames of its own, after a reconnect too (`HsmFeed::frames`) |
| [#2986](https://github.com/marketcalls/openalgo/pull/2986), `b85d84b49` | `screen_instruments`, `detect_signals` and `get_trend_snapshot` read Supertrend's direction the wrong way round | Carried: -1 is up and +1 is down. The tools' names, descriptions and fields are the same |

## Flow departs from the web

The Multi-Leg node reads the row of each leg (`flow/nodes/options.rs`). When a
leg, or an order of a leg that was split, was not placed, the node fails, names
the legs, and its branch stops. The web reads the first `status` alone, which is
`success` whatever became of the legs, so its run logs such a spread as placed.

## The other brokers with GTT

Upstox, Dhan, IndMoney, Pocketful and Rupeezy choose the trigger of a SINGLE in
code of their own, which is right and was not changed.
