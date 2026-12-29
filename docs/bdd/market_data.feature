Feature: Symbols, prices and the market calendar
  A trader, a tool page or an API client finds an instrument, learns when it
  expires and trades, and reads its price from the connected broker.

  # Source: src-tauri/src/services/master_contract_service.rs
  # Test: src-tauri/src/services/master_contract_service.rs "smart_rule_follows_the_web"
  @FR-MKT-01
  Scenario Outline: The symbol master is downloaded only when it is due
    Given the last download of a symbol master was <last>
    When the trader logs in to the broker at <login> IST
    Then the master is <result>

    Examples:
      | last                             | login | result                |
      | never                            | 10:00 | downloaded            |
      | today at 08:30                   | 10:00 | loaded from the store |
      | today at 07:59                   | 10:00 | downloaded            |
      | yesterday at 09:00               | 10:00 | downloaded            |
      | today at 09:00 by another broker | 10:00 | downloaded            |

  # Source: src-tauri/src/services/master_contract_service/cutoff_refresh.rs
  # Test: src-tauri/src/services/master_contract_service/cutoff_refresh/tests.rs "the_poll_across_the_cutoff_refreshes_once"
  # Test: src-tauri/src/services/master_contract_service/cutoff_refresh/tests.rs "a_session_that_slept_across_the_cutoff_refreshes_on_waking"
  @FR-MKT-02
  Scenario Outline: A session left running gets the new day's symbols
    Given a broker session that started yesterday
    When 08:00 IST passes while the computer is <state>
    Then the symbol master is downloaded once
    And it is not downloaded again that day

    Examples:
      | state                 |
      | awake                 |
      | asleep and then wakes |

  # Source: src-tauri/src/services/master_contract_service.rs
  # Test: src-tauri/src/services/master_contract_service/refresh_tests.rs "a_failed_download_keeps_them"
  # Test: src-tauri/src/services/master_contract_service/refresh_tests.rs "a_file_with_no_rows_keeps_them"
  # Test: src-tauri/src/services/master_contract_service/refresh_tests.rs "a_failed_insert_rolls_back_to_the_old_symbols"
  @FR-MKT-03
  Scenario Outline: A bad download does not cost the trader their symbols
    Given a symbol master is loaded
    When the next download <problem>
    Then the symbols loaded before are still found
    And they are still stored for the next start

    Examples:
      | problem                          |
      | fails at the broker              |
      | brings a file without a symbol   |
      | cannot be written to the store   |

  # Source: src-tauri/src/services/master_contract_service.rs
  # Test: src-tauri/src/services/master_contract_service.rs "a_stored_master_loads_only_for_its_owner"
  # Test: src-tauri/src/services/master_contract_service.rs "a_session_without_its_master_holds_no_other_brokers_symbols"
  @FR-MKT-04
  Scenario: One broker's symbols are not used for another
    Given the stored symbol master is Zerodha's
    When the trader connects Angel One
    Then no Zerodha symbol is found
    And loading the stored master is refused, naming the broker it belongs to

  # Source: src-tauri/src/services/symbol_service.rs
  # Test: src-tauri/src/services/symbol_service.rs "search_ranks_like_the_web"
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-MKT-05
  Scenario: The best match comes first
    Given RELIANCE, RPOWER and RIIL are listed on NSE
    When the trader searches for "reliance" on NSE
    Then RELIANCE is the first result
    And the companies with Reliance in their name follow

  # Source: src-tauri/src/brokers/common/underlying.rs
  # Test: src-tauri/tests/it/tools_discovery.rs "every_brokers_master_lists_the_same_calendars"
  # Test: src-tauri/src/services/search_ui_service.rs "typed_discovery_reads_the_underlying_from_the_symbol_not_the_name"
  @FR-MKT-06
  Scenario: Every broker's master gives the same underlyings
    Given a broker whose master writes the contract text in the name column
    When the trader opens a tool that lists underlyings and expiries
    Then NIFTY and its expiries are listed as with any other broker

  # Source: src-tauri/src/services/symbol_service.rs
  # Test: src-tauri/src/services/symbol_service.rs "csv_matches_python_csv_module"
  # Test: src-tauri/src/services/symbol_service.rs "csv_writes_a_fractional_lot_as_the_json_does"
  @FR-MKT-07
  Scenario: The instrument list as a file
    When an API client asks for the instruments of an exchange as CSV
    Then each row has the symbol, broker symbol, token, expiry, strike, lot size and tick size
    And a fractional crypto lot is written as it is

  # Source: src-tauri/src/services/symbol_service.rs
  # Test: src-tauri/src/services/symbol_service.rs "freeze_quantities_come_from_the_nse_table"
  # Test: src-tauri/src/services/symbol_service.rs "index_freeze_limits_from_2_november_2026"
  @FR-MKT-08
  Scenario Outline: Index freeze limits of the NSE table
    When the freeze limit of <underlying> options is looked up
    Then it is <limit> units

    Examples:
      | underlying | limit |
      | NIFTY      | 1800  |
      | BANKNIFTY  | 900   |
      | FINNIFTY   | 1800  |
      | MIDCPNIFTY | 2800  |
      | NIFTYNXT50 | 600   |

  # Source: src-tauri/src/services/options_service/mod.rs
  # Test: src-tauri/src/services/search_ui_service.rs "live_discovery_drops_expired_and_unreadable_dates_at_the_venue_cutoff"
  # Test: src-tauri/src/services/search_ui_service.rs "a_stock_option_is_listed_until_the_fo_close_on_its_expiry_day"
  # Test: src-tauri/src/services/search_ui_service.rs "a_crypto_expiry_leaves_the_lists_at_its_brokers_time"
  # Test: src-tauri/tests/it/tools_discovery.rs "fyers_master_fills_the_option_chain_expiry_dropdown"
  @FR-MKT-09
  Scenario Outline: An expired contract leaves the expiry lists
    Given today is the expiry day of a <contract>
    When a page lists the live expiries after <time> IST
    Then today's expiry is no longer offered
    But it was still offered a minute before <time> IST

    Examples:
      | contract                     | time  |
      | NIFTY option on NFO          | 15:30 |
      | stock option on NFO          | 15:45 |
      | crude oil option on MCX      | 23:55 |
      | BTC option at CoinDCX        | 13:30 |
      | BTC option at Delta Exchange | 17:30 |

  # Source: src-tauri/src/services/symbol_service.rs
  # Test: src-tauri/src/services/symbol_service.rs "expiries_filter_underlying_and_past_dates"
  @FR-MKT-10
  Scenario: The API lists expiries from today on
    Given the date is 3 October 2026
    When an API client asks for the NIFTY futures expiries
    Then 29 September is not listed
    And 27 October comes before 23 November
    And the expiries of NIFTYFPI are not mixed in

  # Source: src-tauri/src/services/contract_session.rs
  # Test: src-tauri/src/services/contract_session/tests.rs "the_expiring_index_option_stops_at_1530_and_is_special"
  # Test: src-tauri/src/services/contract_session/tests.rs "a_later_expiry_and_a_stock_contract_run_to_the_fo_close"
  @FR-MKT-11
  Scenario Outline: When a derivative stops trading on an expiry day
    Given today is an index expiry day
    When the trader looks at a <contract>
    Then its session ends at <close> IST

    Examples:
      | contract                          | close |
      | index option expiring today       | 15:30 |
      | index option of a later expiry    | 15:45 |
      | stock option                      | 15:45 |

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-MKT-12
  Scenario: Sandbox mode shows real prices
    Given sandbox mode is on
    And a broker is connected
    When an API client asks for the quote of RELIANCE
    Then the answer is the broker's quote

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-MKT-13
  Scenario: One unknown symbol does not spoil a multi-quote
    When an API client asks for the quotes of RELIANCE and an unknown symbol
    Then the answer is a success
    And RELIANCE has its price
    And the unknown symbol carries its own error

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-MKT-14
  Scenario: Depth always has five levels a side
    When an API client asks for the depth of an instrument
    Then five bids and five asks are answered
    And a level nobody quotes has a price and quantity of 0

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/src/services/market_data_service.rs "history_drops_the_bar_a_broker_appends_after_the_close"
  # Test: src-tauri/src/services/market_data_service.rs "history_leaves_out_the_bars_a_broker_sends_outside_the_session"
  @FR-MKT-15
  Scenario: Candles stay inside the session
    Given a broker that sends bars from before the open and after the close
    When an API client asks for one-minute candles of that day
    Then only the bars of the exchange's session are answered

  # Source: src-tauri/src/brokers/dhan/data.rs
  # Test: src-tauri/tests/it/broker_dhan_adapter.rs "a_daily_history_has_only_candles_a_chart_can_draw"
  # Test: src-tauri/src/brokers/dhan/tests/history_candles.rs "a_candle_without_a_price_is_left_out_and_not_drawn_to_zero"
  @FR-MKT-47
  Scenario: One bad candle does not cost the whole chart
    Given Dhan's daily history of a futures contract has a close below the candle's low
    When the trader opens the daily chart
    Then the chart is drawn
    And the candle's low is its close

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/src/server/tests/api_parity.rs "history_from_historify_needs_no_broker_session"
  @FR-MKT-16
  Scenario: Stored history without a broker
    Given no broker is connected
    When an API client asks for history with source "db"
    Then the answer comes from Historify
    And when nothing is stored it says to download the data in Historify first

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/src/services/market_data_service.rs "intervals_bucket_like_the_web"
  @FR-MKT-17
  Scenario: The bar sizes the broker serves
    Given a broker that serves 1, 3, 5, 10, 15, 30 and 60 minute and daily bars
    When an API client asks for the intervals
    Then the minute sizes are listed under minutes, 1h under hours and D under days
    And seconds, weeks and months are empty

  # Source: src-tauri/src/db/sqlite/market_calendar.rs
  # Test: src-tauri/tests/it/webui_market.rs "holidays_and_timings_match_the_web_fixtures"
  # Test: src-tauri/tests/it/webui_market.rs "validation_and_key_errors"
  @FR-MKT-18
  Scenario: The Muhurat session is in the calendar
    Given no broker is connected
    When an API client asks for the market timings of Sunday 8 November 2026
    Then NSE is listed with its special session

  # Source: src-tauri/src/db/sqlite/market_calendar.rs
  # Test: src-tauri/src/services/market_calendar_service/web_answers_tests.rs "every_day_of_2027_on_every_exchange"
  # Test: src-tauri/src/services/market_calendar_service/web_answers_tests.rs "every_answer_for_2025_and_2026_is_the_webs"
  @FR-MKT-18
  Scenario: A holiday that closes only some exchanges
    Given no broker is connected
    When an API client asks for the market timings of Friday 1 January 2027
    Then MCX ends at 17:00
    And the other exchanges are listed with their usual hours

  # Source: src-tauri/src/services/market_calendar_service.rs
  # Test: src-tauri/tests/it/webui_market.rs "admin_holiday_changes_reach_the_api"
  # Test: src-tauri/src/services/market_calendar_service/session_tests.rs "a_holiday_added_shuts_the_day_and_the_regular_close_stands_in"
  @FR-MKT-19
  Scenario: A holiday the trader adds takes effect at once
    Given 6 October 2026 is a normal trading day
    When the trader adds a holiday on that day that leaves only MCX open
    Then the API lists only MCX in the timings of that day
    And the app treats the other exchanges as closed on that day

  # Source: src-tauri/src/db/sqlite/market_calendar.rs
  # Test: src-tauri/src/db/sqlite/market_calendar.rs "untouched_legacy_timings_move_to_web_defaults_and_edits_are_kept"
  # Test: src-tauri/src/db/sqlite/market_calendar.rs "a_close_the_trader_set_and_the_cash_close_are_left_alone"
  @FR-MKT-19
  Scenario: An update of the app keeps the timings the trader set
    Given the trader set the NSE open to 09:20 on the Market Timings page
    When a new version of the app starts
    Then NSE still opens at 09:20
    And timings the trader never changed move to the new defaults

  # Source: src-tauri/src/db/sqlite/market_calendar.rs
  # Test: src-tauri/src/db/sqlite/market_calendar/year_2027_tests.rs "what_the_trader_entered_for_2027_is_kept"
  # Test: src-tauri/src/db/sqlite/market_calendar/year_2027_tests.rs "a_holiday_the_trader_deletes_stays_deleted"
  @FR-MKT-19
  Scenario: A new year's holidays leave the trader's own alone
    Given the trader entered a holiday for 26 January 2027
    When a version of the app that has the 2027 holidays starts for the first time
    Then the other holidays of 2027 are on the Market Holidays page
    And the holiday of 26 January 2027 is still the trader's
    And a holiday the trader deletes afterwards does not come back

  # Source: src-tauri/src/services/market_calendar_service.rs
  # Test: src-tauri/src/services/market_calendar_service/ist_clock_tests.rs "a_regular_day_opens_and_closes_on_india_s_clock"
  # Test: src-tauri/src/services/market_calendar_service/ist_clock_tests.rs "the_holidays_of_the_year_it_is_in_india"
  @FR-MKT-20
  Scenario: A computer in another time zone keeps India's market day
    Given the computer runs on UTC
    When the app reads whether the market is open
    Then the day and the hours are those of India
