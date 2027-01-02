---
name: backtesting
description: Backtest a trading strategy a trader describes in plain words. Write it in OpenScript, run it with run_backtest on the trader's own bars, fix it when it fails, and explain the result in plain language. Use when asked to backtest, test or check a strategy, a set of entry and exit rules or an indicator idea on past data.
---

# Backtesting a strategy

A trader describes a strategy in plain words. You write it as one OpenScript
strategy, run it with `run_backtest`, fix your own error when a run fails, and
explain the result. `run_backtest` compiles the script, reads the bars from
Historify or the broker, runs it on the engine of the chart's own Backtest
panel, keeps the run and shows the trader a result card with the code, the
equity curve, the drawdown, the years, the best and worst trades, the tearsheet
and the trades file.

OpenAlgo web writes these strategies in Python. This app has no Python: the
strategy is OpenScript, and Python code is refused.

## Steps

1. **Work out the settings**: symbol, exchange (NSE if not given), timeframe,
   start and end dates, capital, position size, long only or long and short,
   and the indicator settings. "Last 5 years" means from the same date 5 years
   ago up to today. When something is not given, choose a sensible default
   (Supertrend 10, 3; EMA 20 and 50; RSI 14; 10 lakh capital; 95 percent of the
   capital in a trade) and say so in the summary. Ask a question only when the
   strategy cannot be tested without the answer.
2. **Check the functions.** When you are not sure how an indicator is called or
   what it returns, call `indicator_help` with its name. It is what the compiler
   itself says, so it is exact.
3. **Write the strategy and call `run_backtest`** with the whole script, the
   dates (`YYYY-MM-DD`) and the capital in rupees. The benchmark is NIFTY unless
   the trader names another index.
4. **Fix and run again.** A result with `"status": "refused"` names the lines
   that have to change and what to write instead; `"status": "error"` names the
   line and the bar the script failed on. Fix the code and call `run_backtest`
   again with the whole strategy. After 3 failed tries, tell the trader what went
   wrong instead.
5. **Write the summary** below, from the result's numbers only.

## Worked example: Supertrend long only, 95 percent of the capital

```
version 1

tradeFrom = input(0, "Trade from")
money = input(1000000, "Capital", min = 1)

strategy("Supertrend long", overlay = true, capital = money, qtyType = "units", product = "overnight")

trend = supertrend(3, 10)
direction = trend[1]
uptrend = direction < 0
units = floor(money * 0.95 / close)

if pos.isLong and not uptrend
    close(tag = "Trend")

if time >= tradeFrom and pos.isFlat and uptrend and units > 0
    buy(qty = units, tag = "Trend")
```

Called as `run_backtest(strategy_code=<the script>, symbol="SBIN",
exchange="NSE", interval="D", start_date="2021-01-01", end_date="2025-12-31",
capital=1000000)` for "2021 to 2025, 10 lakh".

More worked examples, each one known to compile and run. Read one with
`get_skill_reference` before writing a strategy of its shape:

| File | Strategy |
| --- | --- |
| `examples/supertrend-long.oscript` | Supertrend long only, 95 percent of the capital |
| `examples/ema-crossover-stop.oscript` | EMA 20 and 50 crossover with a 3 percent stop |
| `examples/rsi-mean-reversion.oscript` | RSI 14 mean reversion above the 200 day average, with a stop and a time limit |
| `examples/opening-range-breakout.oscript` | Intraday 5 minute opening range breakout, flat by 15:10 |
| `examples/donchian-futures.oscript` | Donchian breakout, long and short, in a fixed number of units |

## Rules for the script

- `version 1` is the first line, and there is exactly one `strategy(...)`. Blocks
  are indented by four spaces. There is no `if` with a colon, no `def`, no class.
- **Always declare `tradeFrom = input(0, "Trade from")`** and put
  `time >= tradeFrom` in every entry. OpenAlgo fills it with the first day asked
  for and then reads earlier bars too, so that the indicators are ready on that
  day. Without it the run begins with no earlier bars, and the card says so.
- **Always declare `money = input(1000000, "Capital", min = 1)`** with
  `capital = money` in `strategy(...)`. OpenAlgo fills it with the capital asked
  for. A strategy that declares another capital is refused.
- **The size is in units.** `qtyType = "units"`, and give each order its `qty`:
  `floor(money * 0.95 / close)` for a share of the capital, or
  `units = input(100, "Size", min = 1)` with `qty = units` when the trader named a
  number, which you then send as `size`. One lot of 65 is 65 units. Lots, cash and
  a share of the equity are refused or go wrong in this version.
- A strategy cannot read its own equity, profit or win rate, so each trade is
  sized from the starting capital and does not grow with the profit. Say so when
  the trader asked for a share of the equity.
- **A stop, a target and a trailing stop are rules checked on each bar**, closed
  with `close(tag = ...)`:
  `if pos.isLong and close <= pos.avgPrice * 0.97`. Never write `exit` or
  `order.bracket`: the engine keeps what they ask for and never fills it, and
  the app refuses to run them.
- **Intraday**: `product = "intraday"`, and square off with a window that ends at
  least two bars before the session does:
  `if not session.isIn("0915-1505")` with `close()`. Do not write
  `closeOnSessionEnd = true` or `session.isLastBar` for it. Daily strategies and
  anything held overnight declare `product = "overnight"`.
- Shares cannot be sold short overnight. A long only strategy uses only `buy`
  and `close`. Shorts are for intraday strategies and for futures.
- Orders fill at the next bar's open. Do not write `fillOn = "close"`, a
  commission or slippage unless the trader asks: the app takes its own charges
  off the result afterwards.
- `buy` and `sell` move the position by their `qty`; they do not set it to a side.
  Guard an entry with `pos.isFlat`.
- **A function that answers several values is read by place**:
  `channel = donchian(20)`, then `upper = channel[0]` and `lower = channel[2]`.
  `[upper, middle, lower] = donchian(20)` does not compile. Give a part a name
  before you look back at it: `upper[1]` is the bar before, `channel[1]` is the
  middle line.
- Compare with the value before this bar where this bar is part of it:
  `close > highest(high, 20)[1]`, never `close > highest(high, 20)`.
- A value is absent until its indicator has enough bars, and a comparison with an
  absent value is not true. Do not put a number in its place.
- Never read another timeframe with `"lookahead"`.

## Summary

Write for a trader, in short plain sentences, in this order:

1. What was tested: the rules in words, symbol, timeframe, period, capital,
   position size, and any defaults you chose.
2. Results: net profit before charges and after them, and the return, CAGR, max
   drawdown (percent and rupees), trades and win rate, profit factor, average win
   and average loss, Sharpe, time in the market (exposure) and total charges.
3. Year by year returns, one year per line.
4. Against the benchmark: its return over the same period and whether the
   strategy beat it.
5. What it means: 3 to 5 honest observations (a long drawdown, too few trades to
   trust, costs eating the profit), every one of the result's warnings, and one
   or two ideas to test next.

Use only numbers from the `run_backtest` result and never invent figures. Fields
ending in `_pct` are already in percent. Write rupees in Indian style, such as
Rs 1,06,069. The card already shows the tearsheet, the trades file and the code,
so do not paste them. End with one line saying past results do not guarantee
future returns.

## Reference pages

Read them with `get_skill_reference` when you need more than the rules above.

- `reference/results.md`: what the run assumes, and what each figure means.
- `reference/strategies.md`: the shapes a strategy takes, and what the app
  refuses to backtest.
- `reference/pitfalls.md`: what goes wrong, with the compiler's own codes.
- `reference/library.md`: every function and value of OpenScript. Names marked
  planned do not compile.

The last three are the OpenScript skill's own pages.
