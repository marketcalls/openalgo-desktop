Feature: Options and analysis tools
  A trader reads option chains, open interest, volatility and sector strength
  before placing an order. A figure is worked out from real readings, or it is
  missing with a reason.

  Background:
    Given the trader is signed in and the master contract is loaded

  # Source: src/lib/tools.ts
  # Test: none
  @FR-TOOL-01 @no-automated-test
  Scenario Outline: The Tools page opens every tool
    Given the trader is on the Tools page
    When the trader opens <tool>
    Then the page at <address> opens

    Examples:
      | tool               | address                    |
      | Strategy Builder   | /strategybuilder           |
      | Strategy Portfolio | /strategybuilder/portfolio |
      | Sector Rotation    | /sector-rotation           |
      | Option Chain       | /optionchain               |
      | Option Greeks      | /ivchart                   |
      | OI Tracker         | /oitracker                 |
      | OI Range           | /oirange                   |
      | Max Pain           | /maxpain                   |
      | Straddle Chart     | /straddle                  |
      | Straddle PnL       | /straddlepnl               |
      | Vol Surface        | /volsurface                |
      | GEX Dashboard      | /gex                       |
      | Strike Profile     | /strikeprofile             |
      | Gamma Density      | /gammadensity              |
      | IV Smile           | /ivsmile                   |
      | OI Profile         | /oiprofile                 |
      | Arbitrage          | /arbitrage                 |

  # What every tool does

  # Source: src-tauri/src/server/routes/options_tools.rs
  # Test: src-tauri/tests/it/tools.rs "tools_ask_for_a_broker_connection_first"
  # Test: src-tauri/tests/it/tools.rs "arbitrage_universe"
  @FR-TOOL-02
  Scenario: A tool without a broker says what to do
    Given no broker is connected
    When the trader loads OI Tracker for NIFTY
    Then the tool says "Connect your broker to load this data."
    And Arbitrage still lists its pairs

  # Source: src-tauri/src/server/routes/options_tools.rs
  # Test: src-tauri/tests/it/tools.rs "every_tool_route_is_declared_for_the_signed_in_user"
  # Test: src-tauri/tests/it/tools.rs "anonymous_sessions_are_refused_and_writes_need_the_csrf_token"
  @FR-TOOL-02
  Scenario: The tools answer the signed-in trader only
    When a tool's data is asked for without a signed-in session
    Then it is refused

  # Source: src/hooks/useExpiryLookup.ts
  # Test: src/pages/toolsExpiryDiscovery.test.tsx "settles on $outcome with Retry, then recovers"
  @FR-TOOL-03
  Scenario Outline: A tool without expiry dates says why and recovers
    Given the lookup of NIFTY's expiry dates ends with <outcome>
    When the trader opens Max Pain
    Then the page says what happened and offers Retry
    When the trader presses Retry and the dates arrive
    Then the first expiry is selected and the notice is gone

    Examples:
      | outcome                      |
      | no dates                     |
      | no master contract loaded    |
      | OpenAlgo being busy          |
      | OpenAlgo being out of reach  |

  # Source: src/hooks/useExpiryLookup.ts
  # Test: src/pages/OptionChain.discovery.test.tsx "stops waiting for a lookup that never answers (T05)"
  @FR-TOOL-03
  Scenario: A lookup that never answers is given up
    Given the lookup of expiry dates never answers
    When 15 seconds have passed
    Then the Option Chain says it took too long and offers Retry

  # Source: src-tauri/src/services/options_service/mod.rs
  # Test: src-tauri/tests/it/tools.rs "malformed_expiries_are_refused_before_any_broker_request"
  @FR-TOOL-04
  Scenario: A date that does not exist is refused
    When a tool is asked for an expiry that is not a real day
    Then it answers "Invalid expiry_date format. Expected DDMMMYY"
    And nothing was asked of the broker

  # Source: src/hooks/useExpiryLookup.ts
  # Test: src/pages/toolsResponseRaces.test.tsx "keeps the loading state and the result of the newest load only"
  # Test: src/hooks/useExpiryLookup.test.tsx "drops the answer for an underlying the trader has left"
  @FR-TOOL-05
  Scenario: A late answer for the last underlying is dropped
    Given the trader loaded NIFTY and then switched to BANKNIFTY
    When NIFTY's answer arrives while BANKNIFTY is loading
    Then the page goes on loading
    And only BANKNIFTY's figures are shown

  # Source: src/lib/serverSentence.ts
  # Test: src/pages/toolsRefusalMessages.test.tsx "shows the sentence of a busy refusal"
  # Test: src/pages/toolsRefusalMessages.test.tsx "keeps its own text for a server failure"
  @FR-TOOL-06
  Scenario Outline: A refusal is told in words the trader can use
    When a tool's request ends in <failure>
    Then the tool shows <text>

    Examples:
      | failure                      | text                            |
      | a refusal, the broker is busy | the sentence of the refusal    |
      | an internal failure          | its own sentence, no code       |

  # Source: src-tauri/src/services/tools_service.rs
  # Test: src-tauri/tests/it/tools.rs "the_shared_history_gate_is_bounded"
  # Test: src-tauri/tests/it/tools.rs "concurrent_fan_outs_share_the_gate"
  # Test: src-tauri/tests/it/tools.rs "fan_out_spaces_its_starts"
  @FR-TOOL-07
  Scenario: Several tools at once do not flood the broker
    Given three tools each need the history of many contracts
    When they load at the same moment
    Then at most 3 histories are read at a time
    And they start one after the other, with a pause between

  # Option chain and Greeks

  # Source: src-tauri/src/analytics/parity_forward.rs
  # Test: src-tauri/src/services/options_service/pricing_tests.rs "the_chain_outvotes_a_bad_atm_pair_and_says_so"
  @FR-TOOL-08
  Scenario: One old price does not bend a whole chain
    Given the ATM put of a NIFTY chain has an old price
    And the four strikes around it agree on a forward of 24030
    When the Option Chain is loaded with Greeks
    Then the forward is 24030
    And the answer says it came from the strikes around the ATM strike

  # Source: src-tauri/src/services/chain_tools_service.rs
  # Test: src-tauri/tests/it/tools.rs "gex_smile_and_gamma_density"
  @FR-TOOL-08
  Scenario: The ATM call and put read the same volatility
    Given the ATM call and put imply a forward of 25020 and spot is 25010
    When the trader opens IV Smile
    Then the ATM call and put show the same implied volatility

  # Source: src-tauri/src/services/options_service/synthetic.rs
  # Test: src-tauri/src/services/options_service/pricing_tests.rs "an_unpriced_atm_pair_with_no_forward_around_it_is_a_404_carrying_the_underlying"
  @FR-TOOL-08
  Scenario: No forward is invented for a chain that has not traded
    Given the ATM put has not traded and the strikes around it give no forward
    When a synthetic future is asked for
    Then it is refused, with a reason and the price of the underlying

  # Source: src-tauri/src/services/options_service/futures.rs
  # Test: src-tauri/src/services/options_service/pricing_tests.rs "an_mcx_chain_is_priced_against_its_own_contract_months_future"
  # Test: src-tauri/src/services/options_service/pricing_tests.rs "no_future_outliving_the_option_is_a_refusal_not_a_guess"
  @FR-TOOL-09
  Scenario: A crude oil option is priced on its own future
    Given CRUDEOIL futures expire on 19 October and 19 November
    When the chain of 17 November is loaded
    Then it is priced against the November future
    When the chain of 15 January is loaded
    Then it is refused because no future expires on or after it

  # Source: src-tauri/src/services/options_service/expiry_cutoff.rs
  # Test: src-tauri/src/services/options_service/expiry_tests.rs "the_cutoff_follows_the_venue"
  # Test: src-tauri/src/services/options_service/expiry_tests.rs "the_last_hour_is_priced_as_the_time_left"
  @FR-TOOL-10
  Scenario Outline: Time value runs to the exchange's own cut-off
    Given an option of <exchange> expires today
    When its Greeks are worked out
    Then the time left is counted to <time> IST

    Examples:
      | exchange | time  |
      | NFO      | 15:30 |
      | BFO      | 15:30 |
      | CDS      | 12:30 |
      | MCX      | 23:55 |
      | CRYPTO   | 17:30 |

  # Source: src-tauri/src/services/options_service/greeks_answers.rs
  # Test: src-tauri/src/services/options_service/expiry_tests.rs "a_leg_past_its_cutoff_answers_its_settled_greeks"
  # Test: src-tauri/src/services/options_service/expiry_tests.rs "after_the_close_the_leg_has_expired"
  @FR-TOOL-11
  Scenario Outline: After the cut-off a leg shows what it has become
    Given it is 15:35 IST on expiry day
    When the Greeks of <leg> are asked for
    Then the delta is <delta> and there is no implied volatility

    Examples:
      | leg                                   | delta |
      | a RELIANCE call that is in the money  | 1     |
      | a RELIANCE put that is in the money   | -1    |
      | a RELIANCE put out of the money       | 0     |
      | a NIFTY call that is in the money     | 0     |

  # Source: src-tauri/src/services/options_service/greeks_answers.rs
  # Test: src-tauri/src/services/options_service/expiry_tests.rs "after_the_close_the_leg_has_expired"
  @FR-TOOL-11
  Scenario: After the session the option has expired
    Given it is 16:00 IST on expiry day
    When the Greeks of a RELIANCE option are asked for
    Then the answer is "Option has expired on 30-Oct-2026"

  # Source: src-tauri/src/services/options_service/greeks_answers.rs
  # Test: src-tauri/src/services/options_service/expiry_tests.rs "an_iv_the_time_left_cannot_carry_is_not_reported"
  # Test: src-tauri/src/analytics/black76.rs "inside_the_last_day_an_iv_above_500_percent_is_not_reported"
  @FR-TOOL-12
  Scenario: An old price near expiry gives no absurd volatility
    Given 30 minutes are left to the cut-off
    And an option's last price would need 600 percent volatility
    When its Greeks are asked for
    Then no implied volatility is reported and a note says why

  # Source: src/lib/optionGreeks.ts
  # Test: src/lib/optionGreeks.test.ts "leaves unpriced legs null without disturbing their neighbours"
  @FR-TOOL-13
  Scenario: A leg without a price has no Greeks
    Given the put at one strike has no price
    When the chain's Greeks are worked out
    Then that put has none
    And the call at the same strike still has its own

  # Source: src/hooks/useOptionChainLive.ts
  # Test: src/hooks/useOptionChainLive.test.tsx "reports streaming only while prices keep arriving (TOOLS-10)"
  @FR-TOOL-14
  Scenario: The chain does not call old prices live
    Given the Option Chain is showing live prices
    When no price has arrived for more than 15 seconds
    Then it says the prices are old
    When the feed refuses the subscription
    Then it says the feed refused it

  # Source: src/lib/putCallRatio.ts
  # Test: src/pages/OptionChain.test.tsx "reads as a dash with no call OI, not as a ratio of 0"
  # Test: src/pages/toolsNumberFormat.test.tsx "reads as a dash on Max Pain, for open interest and for volume"
  @FR-TOOL-15
  Scenario: The put-call ratio needs calls
    Given an expiry has put open interest and no call open interest
    When the trader opens the Option Chain or Max Pain
    Then the PCR is a dash, not 0

  # Source: src/hooks/useOptionChainPreferences.ts
  # Test: src/hooks/useOptionChainPreferences.test.ts "hides a Greek from both sides in one toggle"
  # Test: src/hooks/useOptionChainPreferences.test.ts "keeps each mode independent"
  @FR-TOOL-16
  Scenario: Hiding a column hides it on both sides
    When the trader hides Vega in the Option Chain
    Then Vega is hidden for calls and for puts
    And the columns of the other view stay as they were

  # Source: src/components/option-chain/chainFormat.ts
  # Source: src/lib/chainQuote.ts
  # Test: src/pages/OptionChain.test.tsx "reads -- in every cell, never 0.00 or 0, and leaves a quoted strike as it is"
  # Test: src/components/option-chain/chainFormat.test.ts "keeps a volume and an open interest of 0 that came with a quote"
  @FR-TOOL-41
  Scenario: A strike the broker sent no quote for
    Given the broker sent no quote for the 25800 call
    When the trader opens the Option Chain
    Then its price, bid, ask, spread, quantities, open interest and volume read --
    But a quoted call that nobody holds yet reads an open interest of 0

  # Source: src/hooks/useOptionChainLive.ts
  # Test: src/hooks/useOptionChainLive.test.tsx "marks a leg the answer held no quote for once a tick gives it a price"
  # Test: src/components/option-chain/chainFormat.test.ts "reads -- for open interest and volume when only the live feed has the leg"
  @FR-TOOL-41
  Scenario: The live feed brings a price for a strike with no quote
    Given the broker sent no quote for a put
    When the live feed sends a price for it
    Then the price is shown
    And its open interest and volume still read --, since the feed does not carry them

  # Open interest

  # Source: src-tauri/src/services/chain_tools_service.rs
  # Test: src-tauri/tests/it/tools.rs "oi_figures_are_refused_when_a_legs_oi_did_not_come_back"
  @FR-TOOL-17
  Scenario Outline: Missing open interest is not a quiet strike
    Given the broker answered 1 of 10 options without open interest
    When the trader loads <tool>
    Then it shows no figures
    And it says open interest did not come back for 1 of 10 options

    Examples:
      | tool          |
      | OI Tracker    |
      | Max Pain      |
      | GEX Dashboard |
      | Gamma Density |
      | OI Profile    |

  # Source: src-tauri/src/services/chain_tools_service.rs
  # Test: src-tauri/tests/it/tools.rs "max_pain_is_not_shown_over_all_zero_open_interest"
  @FR-TOOL-18
  Scenario: Max Pain waits for open interest
    Given open interest is zero at every strike of an expiry
    When the trader opens Max Pain
    Then the page says there is no max pain to show yet

  # Source: src-tauri/src/services/chain_tools_service.rs
  # Test: src-tauri/tests/it/tools.rs "oi_tracker_and_max_pain"
  @FR-TOOL-18
  Scenario: Max pain is the strike where writers lose least
    Given call open interest rises and put open interest falls evenly from 24800 to 25200
    When the trader opens Max Pain
    Then the max pain strike is 25000

  # Source: src-tauri/src/services/chain_tools_service.rs
  # Test: src-tauri/tests/it/tools.rs "oi_profile_shows_no_change_where_the_previous_day_is_unknown"
  # Test: src-tauri/tests/it/tools.rs "oi_profile_reads_no_previous_day_from_a_history_without_oi"
  # Test: src/pages/OIProfile.gaps.test.tsx "leaves a gap where the OI change is unknown, not a bar of zero"
  @FR-TOOL-19
  Scenario: An unknown change in open interest is a gap
    Given the broker's history has no open interest for the day before
    When the trader opens OI Profile
    Then the change at those strikes is left empty, not a bar of zero
    And the page says for how many contracts it is unknown

  # Source: src-tauri/src/services/chain_tools_service.rs
  # Test: src-tauri/src/services/chain_tools_service/mcx_unit_tests.rs "max_pain_weighs_each_mcx_lot_by_its_price_units"
  # Test: src-tauri/src/services/chain_tools_service/mcx_unit_tests.rs "gamma_density_reads_the_units_in_one_count_of_open_interest"
  @FR-TOOL-20
  Scenario Outline: One count of open interest weighs what it stands for
    When exposure is worked out for <underlying>
    Then one count of open interest weighs <weight>

    Examples:
      | underlying | weight                                 |
      | GOLDM      | 10 units, a lot of 100 g per 10 g quoted |
      | NIFTY      | 1 unit, as NSE publishes units         |

  # Source: src/lib/openInterestLots.ts
  # Test: src/lib/openInterestLots.test.ts "reads MCX open interest, published in lots, as it arrives"
  # Test: src/lib/openInterestLots.test.ts "divides NFO open interest, published in units, by the lot size"
  # Test: src/pages/openInterestLots.test.tsx "draws MCX open interest in the lots the exchange publishes"
  @FR-TOOL-21
  Scenario: Open interest reads in lots on every exchange
    When the trader compares the OI Tracker of CRUDEOIL and of NIFTY
    Then CRUDEOIL shows the lots MCX publishes
    And NIFTY shows the published units divided by the lot size

  # Source: src-tauri/src/services/strike_profile_service/mod.rs
  # Test: src-tauri/tests/it/tools.rs "strike_profile_totals_an_open_interest_gap_as_zero"
  @FR-TOOL-22
  Scenario: Strike Profile counts a gap as zero
    Given the quote of one put did not come back
    When the trader opens Strike Profile
    Then the profile is shown with that put at zero open interest

  # Source: src-tauri/src/services/strike_profile_service/mod.rs
  # Test: src-tauri/src/services/strike_profile_service/tests.rs "later_expiry_failure_is_marked_not_fatal"
  # Test: src/pages/StrikeProfile.webParity.test.tsx "selects the nearest six expiries and loads them at a 5% window"
  @FR-TOOL-23
  Scenario: One failed expiry does not cost the grid
    Given the nearest six expiries are selected
    When the second one has no option data
    Then its column says there is no option data for this expiry
    And the other columns show their figures

  # Source: src/components/tools/ToolModelNote.tsx
  # Test: src/pages/toolsModelNotes.test.tsx "says how its numbers are computed and which strikes they cover"
  @FR-TOOL-24
  Scenario Outline: A tool says how its numbers are worked out
    When the trader loads <tool>
    Then a note under the chart says how the numbers are computed
    And it says how many strikes around ATM they cover

    Examples:
      | tool          |
      | GEX Dashboard |
      | IV Smile      |
      | OI Tracker    |
      | Max Pain      |

  # Volatility and straddles

  # Source: src-tauri/src/analytics/chain.rs
  # Test: src-tauri/tests/it/tools.rs "gamma_density_says_when_its_iv_is_assumed"
  # Test: src/pages/toolsModelNotes.test.tsx "says when no price gave an IV and the 15% is assumed"
  @FR-TOOL-25
  Scenario: An assumed volatility is not shown as the market's
    Given no option of the chain has a usable price
    When the trader opens Gamma Density
    Then the page says the bands use an assumed 15 percent volatility
    And it calls them estimates

  # Source: src-tauri/src/services/vol_surface_service.rs
  # Test: src-tauri/src/services/options_service/pricing_tests.rs "the_vol_surface_prices_each_expiry_off_its_own_future_and_names_what_it_leaves_out"
  # Test: src/pages/VolSurface.test.tsx "says which expiry the surface leaves out, and why"
  @FR-TOOL-26
  Scenario: The surface names what it leaves out
    Given no CRUDEOIL future expires on or after 17 December
    When the surface is loaded for the November and December expiries
    Then November is drawn on its own forward
    And the page says December is left out, and why

  # Source: src-tauri/src/analytics/candle_forward.rs
  # Test: src-tauri/tests/it/tools.rs "iv_chart_prices_each_candle_off_its_own_pairs_forward"
  # Test: src-tauri/src/analytics/candle_forward/tests.rs "a_quiet_candle_carries_the_median_of_the_last_five_pairs_before_it"
  # Test: src-tauri/src/analytics/candle_forward/tests.rs "with_no_session_of_three_pairs_the_underlying_stands_in"
  @FR-TOOL-27
  Scenario: The history of Greeks is priced candle by candle
    Given the ATM call and put both traded in a candle
    When the trader opens Option Greeks
    Then that candle is priced on the forward the two imply
    And a candle without trades is priced on the ratio of the candles near it

  # Source: src-tauri/src/analytics/straddle.rs
  # Test: src-tauri/src/analytics/straddle.rs "straddle_follows_the_atm_strike"
  @FR-TOOL-28
  Scenario: The straddle moves with the market
    Given the strikes are 100 and 110
    When the underlying goes from 101 to 112 and back to 104
    Then the chart prices the straddle at 100, 110 and 100
    And a candle in which one leg has no price is left out

  # Source: src-tauri/src/analytics/straddle.rs
  # Test: src-tauri/src/analytics/straddle.rs "simulation_matches_the_hand_computed_web_case"
  # Test: src-tauri/tests/it/tools.rs "straddle_chart_and_simulation"
  @FR-TOOL-29
  Scenario: The straddle simulation lists what it did
    Given an adjustment of 10 points
    When the underlying moves from strike 100 to strike 110 in the simulation
    Then the straddle at 100 is bought back and the one at 110 is sold
    And the trade log shows the entry, the adjustment and the exit at day end

  # Sector rotation and arbitrage

  # Source: src-tauri/src/services/sector_rotation_service/mod.rs
  # Test: src/pages/SectorRotation.test.tsx "asks for the default sector set and ranks what the server sent"
  # Test: src-tauri/src/services/sector_rotation_service/tests.rs "default_map_leaves_off_indices_brokers_rarely_publish"
  # Test: src-tauri/tests/it/api_v1_sector_rotation.rs "broker_source_requires_a_broker_session"
  @FR-TOOL-30
  Scenario: Sector Rotation opens on the NSE sectors
    When the trader opens Sector Rotation for the first time
    Then the 14 default sectors are placed against Nifty 50 on daily closes
    And the closes come from Historify
    When the broker is chosen as the source without a broker login
    Then the request is refused because it needs a broker login

  # Source: src-tauri/src/services/sector_rotation_service/mod.rs
  # Test: src-tauri/src/services/sector_rotation_service/tests.rs "one_missing_index_does_not_cost_the_map"
  # Test: src-tauri/src/services/sector_rotation_service/tests.rs "short_history_is_reported_not_plotted"
  @FR-TOOL-31
  Scenario: One sector without history does not cost the map
    Given Historify has too little history for the Media index
    When the map is loaded
    Then Media is listed as unavailable with the reason
    And the other 13 sectors are placed

  # Source: src-tauri/src/services/sector_rotation_service/mod.rs
  # Test: src-tauri/src/services/sector_rotation_service/tests.rs "missing_benchmark_names_the_fix"
  @FR-TOOL-31
  Scenario: A missing benchmark names the fix
    Given Historify has no history of Nifty 50
    When the map is loaded
    Then it is refused, and the message sends the trader to Historify

  # Source: src-tauri/src/services/sector_rotation_service/mod.rs
  # Test: src/pages/SectorRotation.test.tsx "adds a searched stock, sends it, and keeps it for the next visit"
  # Test: src-tauri/src/services/sector_rotation_service/tests.rs "custom_list_refuses_derivatives_and_oversize"
  @FR-TOOL-32
  Scenario: The trader's own list is kept
    When the trader adds RELIANCE to the map
    Then RELIANCE is placed, also on the next visit
    When a NIFTY future or a 41st symbol is asked for
    Then the request is refused

  # Source: src-tauri/src/services/arbitrage_service.rs
  # Test: src-tauri/src/services/arbitrage_service.rs "pairs_the_three_nearest_futures"
  # Test: src-tauri/src/services/arbitrage_service.rs "pairs_futures_by_the_underlying_in_their_symbol"
  @FR-TOOL-33
  Scenario: Calendar spreads pair the nearest future with the next ones
    Given NIFTY futures of September, October, November and December are listed
    And September's has expired
    When the trader opens Arbitrage
    Then October is paired with November and with December

  # Source: src/pages/Arbitrage.tsx
  # Test: src/pages/Arbitrage.freshness.test.tsx "needs both legs recent and from the same session"
  # Test: src/pages/Arbitrage.freshness.test.tsx "ranks a stale spread below every live one, whatever its size"
  # Test: src/pages/Arbitrage.freshness.test.tsx "offers a spread to trade only while both legs are live"
  @FR-TOOL-34
  Scenario: A spread on an old price cannot be traded
    Given one leg of the widest spread was last priced 30 seconds ago
    When the trader looks at the list
    Then that spread is below every live one
    And its Trade button is off
    When the leg is priced again
    Then the Trade button is on

  # Strategy Builder and Strategy Portfolio

  # Source: src/pages/StrategyBuilder.tsx
  # Test: src/pages/StrategyBuilder.test.tsx "refreshes live market state without overwriting the leg entry price"
  @FR-TOOL-35
  Scenario: The entry price of a leg is the trader's
    Given a leg was added at 125
    When the option trades at 175 and the market is refreshed
    Then the mark of the leg is 175
    And its entry price is still 125

  # Source: src/pages/StrategyBuilder.tsx
  # Test: src/pages/StrategyBuilder.test.tsx "requires a post-reconnect WebSocket tick before returning to Live"
  # Test: src/pages/StrategyBuilder.test.tsx "does not label an authenticated socket Live before its first stream tick"
  @FR-TOOL-36
  Scenario: Live means a price has arrived
    Given Strategy Builder shows Live
    When the feed drops and connects again
    Then it shows Stale
    When the first price arrives on the new connection
    Then it shows Live

  # Source: src/lib/strategyContracts.ts
  # Test: src/lib/strategyContracts.test.ts "rejects an option side that is not listed instead of synthesizing a symbol"
  # Test: src/pages/StrategyBuilder.test.tsx "keeps a saved leg blocked when the restored chain cannot resolve its contract"
  # Test: src/components/strategy-builder/TemplateDialog.test.tsx "PG-22 disables Add Strategy when an offset is outside the loaded chain"
  @FR-TOOL-37
  Scenario: A leg that is not listed cannot be executed
    Given a saved strategy has a leg whose contract is no longer listed
    When the trader opens it
    Then Execute is off
    And a template that needs a strike outside the chain cannot be added

  # Source: src/components/trading/ExecuteBasketDialog.tsx
  # Test: src/components/trading/ExecuteBasketDialog.test.tsx "submits only validated open legs with their own lot and tick metadata"
  # Test: src/components/trading/ExecuteBasketDialog.test.tsx "disables execution when no executable leg remains"
  @FR-TOOL-38
  Scenario: Execute sends the open legs as one basket
    Given a strategy has two open legs and one closed leg
    When the trader executes it
    Then one basket with two orders goes out
    And each order has whole lots and a price on the tick size of its contract

  # Source: src/lib/strategyMath.ts
  # Test: src/lib/strategyMath.test.ts "sees unbounded upside on a call calendar whose quantities cancel"
  # Test: src/lib/strategyMath.test.ts "caps a batman below and leaves its upside loss unbounded"
  @FR-TOOL-39
  Scenario: Risk without a limit is called unlimited
    Given a strategy whose loss grows with the price
    When the trader reads its payoff
    Then the maximum loss is shown as unlimited

  # Source: src-tauri/src/services/strategy_portfolio_service.rs
  # Test: src-tauri/tests/it/tools.rs "strategy_portfolio_crud"
  @FR-TOOL-40
  Scenario: A strategy is saved in one of two lists
    When the trader saves a strategy to MyTrades
    Then it is listed there with its legs and not in Simulation
    When the trader moves it to Simulation
    Then it is listed there

  # Source: src/pages/StrategyPortfolio.tsx
  # Test: src/pages/StrategyPortfolio.errors.test.tsx "says a watchlist failed instead of calling it empty, and Retry recovers"
  # Test: src/pages/StrategyPortfolio.errors.test.tsx "keeps the last loaded list, marked as such, when a refresh fails"
  @FR-TOOL-40
  Scenario: A list that failed to load is not shown as empty
    Given the list of MyTrades cannot be loaded
    When the trader opens the Strategy Portfolio
    Then the page says MyTrades could not be loaded and offers Retry
