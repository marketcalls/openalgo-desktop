# 31 - Tools

## Introduction

The **Tools** page (**Tools** in the side menu, `/tools`) holds OpenAlgo
Desktop's options and market analysis tools. Each card opens one tool. They
read your broker's option chains, quotes, history and live feed, so a broker
must be logged in: without one the page sends you to Select Broker. A tool
shows data only for the exchanges, expiries and fields your broker supplies.
Sector Rotation can also read the history you saved in Historify. Its page
still needs a broker logged in; only a program that asks the
[API](../../api/analytics-services/sectorrotation.md) can use Historify with no
broker logged in.

OpenAlgo Desktop has 17 tools. OpenAlgo web also has the Portfolio
Backtester, SIP Backtester and Portfolio Analyzer; they need Python (pandas)
and are not in the desktop.

## The tools

| Tool | Page | What it does |
| --- | --- | --- |
| Strategy Builder | `/strategybuilder` | Build multi-leg option strategies with live Greeks, a payoff diagram and what-if simulators |
| Strategy Portfolio | `/strategybuilder/portfolio` | Saved strategies in two watchlists, **MyTrades** and **Simulation** |
| Sector Rotation | `/sector-rotation` | Which NSE sectors, stocks and indices are leading, weakening, lagging or improving against a benchmark, with daily or weekly trails, from Historify or your broker ([API](../../api/analytics-services/sectorrotation.md)) |
| Option Chain | `/optionchain` | Live option chain with Greeks, OI, volume and quick order placement |
| Option Greeks | `/ivchart` | Historical IV, Delta, Theta, Vega and Gamma of ATM options |
| OI Tracker | `/oitracker` | CE and PE open interest by strike, with PCR and the ATM strike |
| OI Range | `/oirange` | Open interest for a strike range you choose, with ATM-relative quick picks and an optional 1-minute refresh (off by default) |
| Max Pain | `/maxpain` | The max pain strike and the pain distribution across strikes |
| Straddle Chart | `/straddle` | The ATM straddle with a rolling strike, plus Spot and Synthetic Futures |
| Straddle PnL | `/straddlepnl` | A simulated intraday ATM straddle with automated N-point adjustments and a trade log |
| Vol Surface | `/volsurface` | A 3D implied volatility surface across strikes and expiries |
| GEX Dashboard | `/gex` | Gamma exposure: OI walls, net GEX per strike and the top gamma strikes |
| Strike Profile | `/strikeprofile` | GEX and DEX by strike and expiry as a heatmap, with peaks, the gamma flip and the call and put walls |
| Gamma Density | `/gammadensity` | Gamma times OI density and convexity zones, intraday and to-expiry views, ATM IV and expected-move bands |
| IV Smile | `/ivsmile` | Call and put IV curves, ATM IV and skew |
| OI Profile | `/oiprofile` | Futures candles with the OI butterfly and the daily OI change by strike |
| Arbitrage | `/arbitrage` | Futures calendar spreads on NFO and MCX, ranked by executable spread, with two-leg orders |

### Strategy Builder and Strategy Portfolio

Pick an underlying and expiry, add legs, and read the result on the
**Payoff**, **Greeks**, **P&L**, **Strategy Chart** and **Multi Strike OI**
tabs. **Save Strategy** keeps it in the Strategy Portfolio; **Execute** opens
the legs as one basket order for you to check and send. Basket orders follow the mode switch (sandbox in analyzer mode)
and, because they are sent with your API key, wait in the
[Action Center](../22-action-center/README.md) when Semi-Auto is on. The same
applies to Arbitrage's two-leg orders and to orders from the Option Chain.

### How the numbers are worked out

Under their charts, GEX Dashboard, IV Smile, OI Tracker and Max Pain say how
their numbers are computed: the model (Black-76), the price it is computed
against, and the strikes covered, for example "Totals and PCR cover the 41
strikes around the ATM strike shown here, not the whole option chain. Open
interest is as your broker reports it." GEX, IV Smile, Vol Surface and the
Option Chain's Greeks all compute on the expiry's forward, the one its ATM call
and put imply, checked against the strikes around them; IV Smile says when the
chain gave no forward and the underlying price stood in. These notes are a
desktop addition; the web pages do not show them.

- IV Smile and Vol Surface solve IV off the expiry's forward, so a future
  trading over spot does not show up as skew, and each expiry of the surface
  is priced off its own forward, so a far expiry's carry does not show up as a
  bend in the surface. When an expiry cannot be priced (on MCX, no future
  outlives it, or its future returned no price), the surface leaves it out and
  says which and why.
- Option Greeks (`/ivchart`) prices each candle off the forward its own call
  and put imply, so a future trading over spot does not lift the call's IV and
  lower the put's. A candle in which one leg did not trade is priced at the
  median forward-to-underlying ratio of the nearest candles of the same
  session that gave one, once three have; a session with fewer borrows the
  nearest session's ratio, and with none in the chart reads off the underlying
  as before. Each point's `forward_source` says which it was.
- On MCX, every tool prices an option against the future it is written on,
  the first that expires on or after it, not the near-month future.

Gamma Density says so when no option price in the chain gave an implied
volatility: its bands and densities then use an assumed IV and are estimates.

In the Option Chain, a price, open interest or Greek that OpenAlgo does not have
(no quote, an expired chain, a price that gives no IV) shows as `--`, never as
0.00. `--` means "not known", not "zero".

- **Near expiry.** Time to expiry is the real time left to the cut-off: 15:30
  IST for NFO and BFO, 12:30 for CDS, 17:30 for crypto, and for MCX the close
  of that day's session in the market calendar (set it to 23:30 in **System**,
  **Admin**, **Market Timings** while the US is on daylight saving time). Inside the last day
  an IV above 500 percent is not shown: the price behind it is a last trade
  from earlier. From the cut-off to the close a stock option, or an MCX
  option on a commodity future, in the money shows delta 1 (call) or -1
  (put), because it ends as a position in its underlying; index, currency,
  crypto and MCX index options show 0.
- **Open interest in lots and units.** NSE and BSE publish open interest in
  units and MCX in lots. GEX, Strike Profile, Gamma Density and Max Pain weigh
  each MCX lot by the units its price is quoted in (a GOLDM lot is 100 g quoted
  per 10 g, so 10; a CRUDEOIL lot is 100 barrels, so 100), and NFO and BFO
  open interest is counted once, not again times the lot size. OI Tracker,
  OI Range and the GEX walls show open interest in lots.
- **PCR** shows as a dash when the expiry has no call open interest to divide
  by, not as 0.

## When open interest is missing

Some brokers answer an option chain without open interest for some options.
OpenAlgo Desktop does not count a missing value as zero:

- **OI Tracker, OI Range, Max Pain, GEX Dashboard, Gamma Density and OI
  Profile** show no OI figures for that chain and say why, for example: "Open
  interest did not come back from your broker for 12 of 82 options of NIFTY
  27-OCT-26, so the OI figures are not shown: a missing value would read as
  zero. Try again shortly." A gap would otherwise look like a quiet strike and
  move PCR, max pain and the walls.
- **Strike Profile** is the exception. It matches OpenAlgo web exactly
  (maintainer decision, 2026-10-20): an option whose quote or open interest
  did not come back is counted as zero open interest, and the page does not
  mark it. Keep this in mind when a strike looks empty on a broker that
  sometimes leaves OI out.

OpenAlgo web counts missing open interest as zero in every tool.

## Strike Profile in detail

Strike Profile shows gamma exposure (GEX) and delta exposure (DEX) for every
strike of several expiries at once, as a strike-by-expiry grid. It is the same
as on OpenAlgo web.

- **Units.** Values are in rupees crore. GEX is what hedgers would trade for a
  1% move in the underlying, calls positive and puts negative. DEX is the
  delta-weighted open interest (call delta times OI plus put delta times OI,
  times spot).
- **Expiries.** One column per expiry, labelled with its days to expiry. The
  nearest six are selected by default; choose more from the expiry list (up to
  20 in one request). Each expiry is one option chain request to your broker,
  so add more only if your broker answers quickly.
- **Exposure**: **GEX** or **DEX**. **View**: **Table** (the heatmap) or
  **Chart** (the net per strike, summed across the selected expiries).
  **Panes**: **1** or **2**, to see GEX and DEX together.
- **Peaks**: mark each expiry's largest positive and negative strike
  (**All**), only the larger of the two (**Max**), or none (**Off**). A near
  expiry always carries far more gamma than a far one; the peaks make a level
  on a far expiry visible.
- **Shade**: colour each cell against the whole grid (**Global**) or against
  its own expiry's largest value (**Per expiry**).
- **Flip** is the underlying price at which total GEX across the selected
  expiries changes sign, found by re-pricing every option's gamma at nearby
  prices. **C wall** and **P wall** are the strikes with the most call and put
  GEX.
- **Range**: the strikes shown around spot (**±2%**, **±5%**, **±10%** or
  **All**). The copy button copies the table.

If your broker is busy, a request may be refused for a moment; refresh again.

## Tips

- Stay logged in to your broker and keep the feed running; the tools stream
  live prices. Check **System**, **Admin**, **Diagnostics**, **Run checks** if
  prices look frozen (see [29 - Troubleshooting](../29-troubleshooting/README.md#check-the-health-page-and-run-diagnostics)).
- An empty tool usually means the underlying has no options at your broker,
  the expiry has passed, or the master contract has not loaded.
- The tools follow your theme and accent colour.
- The options tools and Strategy Builder write numbers the Indian way
  (1,23,456.78): prices to two decimals, strikes as listed, and open interest
  and GEX totals in lakh (L) and crore (Cr). A time is shown with its date on
  the Indian clock (07 Dec 2026, 10:15 IST).

## Related

- [11 - Order Types](../11-order-types/README.md)
- [13 - Basket Orders](../13-basket-orders/README.md)
- [24 - PnL Tracker](../24-pnl-tracker/README.md)
- [32 - Charting Terminal](../32-charting-terminal/README.md)

---

**Previous**: [30 - FAQs](../30-faqs/README.md)

**Next**: [32 - Charting Terminal](../32-charting-terminal/README.md)
