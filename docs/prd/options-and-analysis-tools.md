# Options and analysis tools

The Tools page (`/tools`) and the 17 tools behind it: option chains and
Greeks, open interest, volatility, straddles, a strategy builder, calendar
spreads and sector rotation. They are for the trader who studies a market
before placing an order. Their rule is that a figure on screen is either worked
out from real readings, or missing with a reason, never quietly wrong.

## Scope

In scope, in the desktop app and the server build alike:

- the 17 tools, their pages and the figures they show
- the option pricing they share with the REST API: option chain, option
  Greeks, synthetic future
- what a tool says when a broker, a date, a price or open interest is missing

Out of scope: order placement itself ([orders.md](orders.md)), quotes, history
and the master contract ([market-data.md](market-data.md)), the scalping
strike lists ([scalping.md](scalping.md)), charts at `/trading`
([charting-terminal.md](charting-terminal.md)) and downloaded history
([historify.md](historify.md)).

## Requirements

### The tools page and what every tool does

- **FR-TOOL-01** The Tools page lists 17 tools, and each opens on a page of its own. (`src/lib/tools.ts`)
- **FR-TOOL-02** A tool that needs prices says "Connect your broker to load this data." when no broker is connected; Arbitrage's list of pairs, lot sizes and the Strategy Portfolio work without one. (`src-tauri/src/server/routes/options_tools.rs`)
- **FR-TOOL-03** When expiry dates cannot be had, the tool says why (no dates, no master contract, OpenAlgo busy or out of reach) and offers Retry, at the latest after 15 seconds. (`src/hooks/useExpiryLookup.ts`)
- **FR-TOOL-04** An expiry that is not a real `DDMMMYY` date is refused before anything is asked of the broker. (`src-tauri/src/services/options_service/mod.rs`)
- **FR-TOOL-05** A tool shows only the answer to its newest request, never the late answer for an underlying the trader has left. (`src/hooks/useExpiryLookup.ts`)
- **FR-TOOL-06** When a request is refused because the broker is busy, the tool shows that sentence; for an internal failure it shows its own plain sentence. (`src/lib/serverSentence.ts`)
- **FR-TOOL-07** All tools together read at most 3 histories at a time and start them at least 340 ms apart. (`src-tauri/src/services/tools_service.rs`)

### Option chain and Greeks

- **FR-TOOL-08** An expiry is priced with Black-76 on the forward its ATM call and put imply; when the strikes around them agree on another forward, that one is used, and the answer names which. (`src-tauri/src/analytics/parity_forward.rs`)
- **FR-TOOL-09** An MCX option is priced against the first future that expires on or after it; when there is none, the request is refused instead of priced on another month. (`src-tauri/src/services/options_service/futures.rs`)
- **FR-TOOL-10** Greeks count the real time left to the cut-off: 15:30 IST for NFO and BFO, 12:30 for CDS and BCD, the session close in the market calendar for MCX and NCO, 17:30 for crypto. (`src-tauri/src/services/options_service/expiry_cutoff.rs`)
- **FR-TOOL-11** From the cut-off to the session close a leg carries its settled Greeks: delta 1 or -1 in the money when it is delivered, 0 when it settles in cash; after the close it has expired. (`src-tauri/src/services/options_service/greeks_answers.rs`)
- **FR-TOOL-12** An implied volatility above 500 percent with less than a day left, or for a price no volatility can give, is not reported, and a note says why. (`src-tauri/src/services/options_service/greeks_answers.rs`)
- **FR-TOOL-13** A Greek that cannot be worked out for one leg is left out for that leg only, never written as 0. (`src/lib/optionGreeks.ts`)
- **FR-TOOL-14** The Option Chain says it is live only while prices arrive: after 15 seconds without one it says the prices are old, and a refusal from the feed is shown as such. (`src/hooks/useOptionChainLive.ts`)
- **FR-TOOL-15** The put-call ratio is a dash when there is no call open interest to divide by, on every page that shows it. (`src/lib/putCallRatio.ts`)
- **FR-TOOL-16** A column of the Option Chain is shown or hidden on the call and put side together, and the choice is kept for each view. (`src/hooks/useOptionChainPreferences.ts`)
- **FR-TOOL-41** A figure of the Option Chain that did not come reads `--`, never 0.00 or 0; an open interest or a volume of 0 that came with a quote reads 0. (`src/components/option-chain/chainFormat.ts`)

### Open interest

- **FR-TOOL-17** OI Tracker, OI Range, Max Pain, GEX Dashboard, Gamma Density and OI Profile show no figures when the open interest of any option did not come back, and say for how many. (`src-tauri/src/services/chain_tools_service.rs`)
- **FR-TOOL-18** Max Pain is not shown when open interest is zero at every strike. (`src-tauri/src/services/chain_tools_service.rs`)
- **FR-TOOL-19** OI Profile leaves a gap where the previous day's open interest is unknown, and counts the contracts that lack it. (`src-tauri/src/services/chain_tools_service.rs`)
- **FR-TOOL-20** Exposure and pain weigh an MCX lot by the units its price is quoted in, and count NFO and BFO open interest once, not again times the lot size. (`src-tauri/src/services/chain_tools_service.rs`)
- **FR-TOOL-21** OI Tracker, OI Range and the GEX walls show open interest in lots. (`src/lib/openInterestLots.ts`)
- **FR-TOOL-22** Strike Profile counts missing open interest as zero, exactly as OpenAlgo web does. (`src-tauri/src/services/strike_profile_service/mod.rs`)
- **FR-TOOL-23** Strike Profile marks a later expiry that failed as unavailable and still shows the others. (`src-tauri/src/services/strike_profile_service/mod.rs`)
- **FR-TOOL-24** GEX Dashboard, IV Smile, OI Tracker and Max Pain say under the chart how the numbers are worked out and how many strikes they cover. (`src/components/tools/ToolModelNote.tsx`)

### Volatility and straddles

- **FR-TOOL-25** Gamma Density says when no price gave an implied volatility and an assumed 15 percent is used, and when a leg borrowed the volatility of others. (`src-tauri/src/analytics/chain.rs`)
- **FR-TOOL-26** Vol Surface prices each expiry on its own forward and names every expiry it leaves out, with the reason. (`src-tauri/src/services/vol_surface_service.rs`)
- **FR-TOOL-27** Option Greeks prices each candle on the forward its own call and put imply, and a candle without trades on the ratio of its neighbours. (`src-tauri/src/analytics/candle_forward.rs`)
- **FR-TOOL-28** The Straddle Chart follows the ATM strike from candle to candle and leaves out a candle in which one leg has no price. (`src-tauri/src/analytics/straddle.rs`)
- **FR-TOOL-29** Straddle PnL simulates selling the ATM straddle and moving it to the new ATM strike after the chosen number of points, and lists every entry, adjustment and exit; it sends no order. (`src-tauri/src/analytics/straddle.rs`)

### Sector rotation and arbitrage

- **FR-TOOL-30** Sector Rotation opens with 14 NSE sectors against Nifty 50 on daily closes from Historify, which needs no broker; the broker's history can be chosen instead. (`src-tauri/src/services/sector_rotation_service/mod.rs`)
- **FR-TOOL-31** A symbol without enough history is named with the reason and does not cost the rest of the map; a missing benchmark is refused and names the fix. (`src-tauri/src/services/sector_rotation_service/mod.rs`)
- **FR-TOOL-32** The trader can make a list of up to 40 stocks and indices, kept for the next visit; futures and options are refused. (`src-tauri/src/services/sector_rotation_service/mod.rs`)
- **FR-TOOL-33** Arbitrage pairs the nearest future of an underlying with its next and third one, never an expired one. (`src-tauri/src/services/arbitrage_service.rs`)
- **FR-TOOL-34** A spread whose legs are not both recent, less than 6 seconds old, and from the same feed connection ranks below every live one and cannot be traded. (`src/pages/Arbitrage.tsx`)

### Strategy Builder and Strategy Portfolio

- **FR-TOOL-35** A refresh of the market moves the marks and Greeks of a strategy and never the entry price of a leg. (`src/pages/StrategyBuilder.tsx`)
- **FR-TOOL-36** Strategy Builder says Live only after a price has arrived on the present feed connection. (`src/pages/StrategyBuilder.tsx`)
- **FR-TOOL-37** A leg stands for a listed contract; while its contract is not found, the strategy or template cannot be added or executed. (`src/lib/strategyContracts.ts`)
- **FR-TOOL-38** Execute sends one basket of the open legs that are valid, with whole lots and prices on the tick size; closed legs are left out. (`src/components/trading/ExecuteBasketDialog.tsx`)
- **FR-TOOL-39** Profit or loss without a limit is shown as unlimited, never as the largest value on the chart. (`src/lib/strategyMath.ts`)
- **FR-TOOL-40** Strategies are saved in two lists, MyTrades and Simulation; a list that cannot be loaded says so and is not shown as empty. (`src-tauri/src/services/strategy_portfolio_service.rs`)

## Limits and defaults

| Item | Value | Read from |
| --- | --- | --- |
| Expiry lookup given up after | 15 seconds | `src/hooks/useExpiryLookup.ts` |
| Histories read at once by all tools | 3, started 340 ms apart | `src-tauri/src/services/tools_service.rs` |
| Strikes read either side of ATM | OI Tracker, OI Range, Max Pain and Gamma Density 23, GEX 45, IV Smile 25, OI Profile 20 | `src-tauri/src/services/chain_tools_service.rs` |
| Vol Surface | at most 8 expiries, 5 to 40 strikes either side | `src-tauri/src/server/routes/options_tools.rs` |
| Strike Profile | nearest 6 expiries at 5 percent by default; at most 20 expiries; 2, 5 or 10 percent, or all | `src-tauri/src/services/strike_profile_service/mod.rs` |
| Implied volatility not reported | above 500 percent with less than 1 day left | `src-tauri/src/analytics/black76.rs` |
| Assumed volatility in Gamma Density | 15 percent | `src-tauri/src/analytics/chain.rs` |
| Agreement needed for a forward | within 2 percent | `src-tauri/src/analytics/parity_forward.rs` |
| Widest date window of a builder chart | 400 days | `src-tauri/src/analytics/series.rs` |
| Time spent on the previous day's OI | 60 seconds a request | `src-tauri/src/services/chain_tools_service.rs` |
| Option chain counted as live | a price in the last 15 seconds | `src/hooks/useOptionChainLive.ts` |
| Arbitrage leg counted as live | a price in the last 6 seconds | `src/pages/Arbitrage.tsx` |
| Arbitrage exchanges | NFO and MCX by default; BFO and CDS on request | `src-tauri/src/services/arbitrage_service.rs` |
| Sector Rotation | 40 symbols, trail of 30 points, closes reused for 5 minutes | `src-tauri/src/services/sector_rotation_service/mod.rs` |
| `/api/v1/optiongreeks` and `/api/v1/sectorrotation` | 30 requests a minute | `src-tauri/src/server/ratelimit/api_limits.rs` |

## Different from OpenAlgo web

- Portfolio Backtester, SIP Backtester and Portfolio Analyzer are left out:
  they need Python (pandas), which the app does not carry.
- Missing open interest refuses the OI tools. The web counts it as zero, which
  reads as a quiet strike. Strike Profile keeps the web's way on purpose, and
  `/api/v1/optionchain` keeps the web's zeros for API clients.
- An unknown change in open interest is a gap. The web shows the whole open
  interest as one day's build-up.
- A failed expiry lookup says so and offers Retry. The web leaves an empty
  list and a spinner. Strike Profile keeps the web's way here too.
- The notes under the charts, and the word that a volatility is assumed, are
  desktop additions.
- A spread with one old price ranks below the live ones and cannot be traded.

## Related

- Feature file: [analysis_tools.feature](../bdd/analysis_tools.feature)
- User guide: [Tools](../userguide/31-tools/README.md)
- API: [OptionChain](../api/options-services/optionchain.md),
  [OptionGreeks](../api/options-services/optiongreeks.md),
  [MultiOptionGreeks](../api/options-services/multioptiongreeks.md),
  [SyntheticFuture](../api/options-services/syntheticfuture.md),
  [SectorRotation](../api/analytics-services/sectorrotation.md)
- Related requirements: [market-data.md](market-data.md),
  [orders.md](orders.md), [historify.md](historify.md)
