# What a backtest assumes, and what its figures mean

## How it runs

- **One engine.** The strategy runs on the engine of the chart's Backtest panel,
  so the same script, bars, capital and size give the same trades there.
  `net_profit_before_charges` is the panel's net profit.
- **Bars.** They come from Historify when it has any for the period, otherwise
  from the broker. `data.source` names which, `data.bars` counts them, the ones
  before the first day included. A day with no bars stays one: nothing is filled
  in, and a long stretch without any is a warning.
- **The start.** With a "Trade from" input the run reads earlier bars (about 800
  days for daily bars, about 600 bars for shorter ones) so that the indicators are
  ready. Without it there are none and the first trades may be wrong.
- **Fills.** A market order fills at the open of the next bar. A rule that reads
  the close is therefore acted on one bar later, and a gap is taken in full. No
  slippage is added unless the script declares it.
- **Money.** Nothing checks margin or whether the capital covers a trade. A
  position larger than the account is a warning. No interest is counted, and a
  dividend, a split or a bonus counts only as far as the bars are adjusted for it.
- **The last bar.** A position still open then is marked at its close. It is in
  `end_equity` and the return, and not in the net profit, the trades or the win
  rate.

## Charges

They are worked out after the run from each fill, by the app's own rate card
(Sandbox, Charges): the trader's own brokerage, STT or CTT, exchange charges, SEBI
charges, stamp duty and GST. `rate_card` names it, what the trades were billed as
and the day the rates are of. A trade of an earlier year pays those rates too.

Shares opened and closed on one day by an intraday strategy pay the intraday
rates; everything else pays the delivery or the derivative ones. A turn from long
to short is two fills and pays brokerage twice. The depository's charge for a sale
of delivered shares is left out. An index has no rates, because it is not traded
itself. A strategy that declares a commission pays that and not the rate card.

## The figures

| Field | What it says |
| --- | --- |
| `net_profit_before_charges` | closed trades, as the chart's panel shows them |
| `net_profit` | the same after the charges |
| `total_return_pct` | the account at the end against the capital, charges taken off |
| `cagr_pct` | that as a yearly rate; absent for less than 30 days |
| `max_drawdown_pct`, `max_drawdown_amount` | the deepest fall from a high of the account |
| `max_drawdown_days`, `longest_drawdown_days` | how long that fall took to its end, and the longest time below a high |
| `trades`, `open_trades`, `win_rate_pct` | closed trades, those still open, and the share of closed ones that made money after charges |
| `profit_factor` | what the winners made for each rupee the losers lost; absent without a loser |
| `expectancy`, `average_win`, `average_loss`, `payoff_ratio` | per closed trade, after charges |
| `volatility_pct`, `sharpe`, `sortino` | from daily returns, 252 days to a year, no risk-free rate taken off |
| `calmar` | the yearly rate for each percent of the deepest fall |
| `exposure_pct` | the share of bars it held something |
| `turnover`, `total_costs` | what was bought and sold, and what that cost |
| `yearly_returns_pct` | each calendar year; the first and the last may be part of one |
| `benchmark_return_pct` | the index over the same days, from its own daily closes |

## What to doubt

- **Fewer than about 30 trades** say little: one of them can be the whole result.
- **A result that lives on one year** or on its best trade. Look at the years and
  at `best_trades` against the net profit.
- **Settings found by trying many.** Test them on days that were not used to find
  them.
- **Charges near the profit before them.** A strategy that trades often on short
  bars often loses after charges what it seems to make before them.
- **Today's symbols.** A list of shares chosen today leaves out those that fell
  out of the index, which makes the past look better than it was.
