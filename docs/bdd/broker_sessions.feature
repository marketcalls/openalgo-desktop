Feature: Broker keys, sign-in and sessions
  A trader saves a broker's keys once, logs in to one broker a day, and is never
  moved to another broker or account while something still depends on the first.

  Background:
    Given a trader signed in to OpenAlgo

  # ------------------------------------------------------------------ keys

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "a_blank_key_keeps_the_saved_value"
  @FR-BRK-03
  Scenario: A key left blank keeps the saved one
    Given Zerodha's keys are saved
    When the trader saves Broker Configuration with only a new API secret typed
    Then the API secret is replaced
    And the API key stays as it was

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "masks_every_saved_key_and_never_returns_one_in_full"
  @FR-BRK-04
  Scenario: A saved key is shown masked
    Given a broker's API key and API secret are saved
    When Broker Configuration reads what is saved
    Then a long key comes back as its first three and last three characters with *** between
    And a short key comes back as *** alone
    And the full value is nowhere in the answer

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "a_first_save_needs_every_required_key_in_its_format"
  # Test: src-tauri/src/server/tests/broker_config.rs "a_joined_key_with_an_empty_part_is_not_saved"
  @FR-BRK-05
  Scenario: Half a set of keys is not saved
    Given no keys are saved for the broker
    When the trader saves without one of the keys that broker needs
    Then the save is refused with the name of the missing key
    And nothing is saved for that broker

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "flow04_new_keys_for_the_logged_in_broker_end_its_session_after_confirming"
  @FR-BRK-07
  Scenario: New keys for the logged-in broker end its session
    Given the trader is logged in to a broker
    When they save new keys for it without confirming
    Then the save is refused and the session goes on
    When they confirm
    Then the new keys are saved and the broker session ends

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "flow04_new_keys_for_the_logged_in_broker_end_its_session_after_confirming"
  # Test: src/pages/BrokerConfig.test.tsx "saves a logged-in broker's redirect URL without ending its session"
  @FR-BRK-07
  Scenario: A new redirect URL alone ends nothing
    Given the trader is logged in to a broker
    When they change only its redirect URL
    Then the address is saved
    And the broker session goes on

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "forgetting_the_logged_in_broker_signs_out_of_it"
  # Test: src-tauri/src/server/tests/broker_config.rs "forget_clears_only_that_brokers_keys"
  @FR-BRK-07
  Scenario: Forgetting the logged-in broker asks first
    Given the trader is logged in to a broker
    When they choose Forget this broker
    Then OpenAlgo asks before it does anything
    And after the confirmation the session ends and that broker's keys are gone
    And the keys of other brokers stay

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "an_empty_redirect_url_means_automatic"
  @FR-BRK-08
  Scenario: The redirect URL is filled in, and a wrong one is refused
    When the trader leaves Zerodha's redirect URL empty
    Then OpenAlgo uses its own address ending in /zerodha/callback
    When they type an address that does not end in /zerodha/callback
    Then the save is refused

  # ------------------------------------------------- sign-in on a website

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests.rs "zerodha_oauth_round_trip_uses_request_token_and_verifies_state"
  @FR-BRK-09
  Scenario: A website sign-in completes once
    Given the trader started Login with Zerodha
    When Zerodha sends the browser back with its answer
    Then the broker session starts and the dashboard opens
    And the same address opened again is refused
    And an address with a made-up sign-in reference is refused

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests.rs "oauth_state_expires_and_is_bound_to_the_broker"
  @FR-BRK-09
  Scenario: A sign-in left too long has to be started again
    Given the trader started a broker's website login 11 minutes ago
    When the broker sends the browser back
    Then the sign-in is refused as expired
    And a reference made for one broker is refused at another broker's address

  # Source: src-tauri/src/db/sqlite/oauth_state.rs
  # Test: src-tauri/src/server/tests.rs "forged_state_less_callbacks_are_refused"
  # Test: src-tauri/src/server/tests.rs "state_less_callbacks_are_bound_to_the_browser_session"
  @FR-BRK-10
  Scenario: A broker that sends no reference back completes only the newest sign-in
    Given a broker that does not return OpenAlgo's sign-in reference
    And the trader started a login from this browser
    When the broker sends this browser back within 3 minutes
    Then the newest sign-in started here is completed
    But after more than 3 minutes it is refused
    And from another browser it is refused

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests.rs "aliceblue_callback_for_another_account_is_refused"
  # Test: src-tauri/src/server/tests.rs "first_state_less_sign_in_needs_the_saved_client_id"
  @FR-BRK-11
  Scenario: Another person's account cannot be slipped in
    Given Alice Blue is set up with the trader's User ID
    When a login for a different Alice Blue account comes back
    Then it is refused as a different account
    And no broker session is stored

  # ---------------------------------------------- form and saved-keys login

  # Source: src-tauri/src/brokers/catalog.rs
  # Test: src-tauri/src/server/tests.rs "login_forms_follow_the_brokers_own_fields"
  # Test: src/pages/BrokerTOTP.test.tsx "shows only the broker's own fields and a link back to Select Broker"
  @FR-BRK-12
  Scenario: A login card asks only what the broker needs
    When the trader opens the login card of a form broker
    Then it shows that broker's own fields and no others
    And a field left out is named, such as "Enter the MPIN to sign in." for Kotak

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src/pages/BrokerSelect.test.tsx "signs a saved-keys broker in with one action, without a form"
  @FR-BRK-13
  Scenario: A saved-keys broker signs in with one click
    Given the keys of 5 Paisa (XTS) are saved
    When the trader chooses Login with 5 Paisa (XTS)
    Then the broker session starts without a form
    And the dashboard opens

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests.rs "every_way_to_create_a_broker_session_refuses_a_forged_attempt"
  @FR-BRK-13
  Scenario: A link from elsewhere signs in to nothing
    Given a broker's keys are saved
    When a page from another site opens or posts to that broker's callback address
    Then no broker session starts

  # Source: src/pages/BrokerSelect.tsx
  # Test: src/pages/BrokerSelect.test.tsx "shows the reason OpenAlgo kept on that broker's card"
  # Test: src/pages/BrokerSelect.test.tsx "never shows text from the address"
  @FR-BRK-14
  Scenario: A refused login says why, in OpenAlgo's words
    Given the broker's website login failed
    When the trader is sent back to Select Broker
    Then the reason OpenAlgo recorded is on that broker's card
    And text put into the page address is not shown

  # ------------------------------------------------- one broker at a time

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "a_sign_in_ends_any_other_brokers_session_first"
  # Test: src-tauri/src/server/tests/broker_config.rs "two_sign_ins_completing_together_leave_one_session"
  @FR-BRK-15
  Scenario: Only one broker is logged in
    Given the trader is logged in to broker A
    When a sign-in to broker B completes
    Then broker A's session has ended and broker B's is the only one
    And two sign-ins that complete at the same moment also leave only one

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "a_login_ends_the_session_another_broker_left_stored"
  @FR-BRK-15
  Scenario: A session another broker left stored
    Given broker A's session is still stored although nobody is logged in
    When a sign-in to broker B completes
    Then broker A's stored session has ended too

  # Source: src-tauri/src/services/broker_auth_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "a_failed_or_abandoned_sign_in_to_another_broker_keeps_the_logged_in_one"
  # Test: src/pages/BrokerSelect.test.tsx "starts the new sign-in without ending the live session"
  @FR-BRK-16
  Scenario: A login that is not finished changes nothing
    Given the trader is logged in to broker A
    When they start a login to broker B and close the broker's page
    Then broker A stays connected

  # Source: src-tauri/src/services/broker_switch.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row1_running_live_automation_refuses_the_switch_and_names_it"
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row2_orders_with_an_unknown_outcome_refuse_the_switch"
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row3_exits_still_filling_refuse_the_switch"
  # Test: src-tauri/src/services/broker_switch.rs "names_what_blocks_the_switch_in_a_traders_words"
  @FR-BRK-17
  Scenario Outline: A switch waits for what still runs
    Given the trader is logged in to broker A with <what> on it
    When they try to switch to broker B
    Then the switch is refused, naming <what>
    And the message ends with "Nothing was changed."

    Examples:
      | what                                      |
      | a running Live strategy                   |
      | a running Live OpenScript run             |
      | a position with a scalping stop or target |
      | an order whose outcome is not known       |
      | an exit still filling                     |

  # Source: src-tauri/src/services/broker_switch.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row1_a_completed_sign_in_to_another_broker_is_refused_too"
  @FR-BRK-17
  Scenario: Automation started during a login still stops the switch
    Given a login to broker B is under way
    When a Live strategy is started on broker A before that login completes
    Then the completed login to broker B is refused
    And broker A stays connected

  # Source: src-tauri/src/services/broker_switch.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row4_manual_orders_and_positions_stay_and_do_not_block"
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row5_sandbox_runs_do_not_block"
  @FR-BRK-18
  Scenario: Hand-placed orders and sandbox runs do not stop a switch
    Given broker A holds a position and a working order placed by hand
    And a strategy runs in sandbox mode
    When the trader confirms the switch to broker B
    Then broker B is logged in
    And the position and the order stay at broker A

  # Source: src-tauri/src/services/broker_switch.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_refused_when_the_check_cannot_answer"
  @FR-BRK-19
  Scenario: No answer is not a yes
    Given OpenAlgo cannot read what still depends on broker A
    When the trader tries to switch to broker B
    Then the switch is refused and broker A stays connected

  # Source: src-tauri/src/services/broker_switch.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row1_a_sign_in_with_no_session_is_refused_while_automation_trades_elsewhere"
  @FR-BRK-20
  Scenario: Logging out does not free a running strategy's broker
    Given a Live strategy trades on broker A
    And broker A's session has ended
    When the trader logs in to broker B
    Then the login is refused, naming the strategy on broker A

  # -------------------------------------------------------- the day's session

  # Source: src-tauri/src/services/broker_auth_service/resume.rs
  # Test: src-tauri/src/server/tests.rs "login_resumes_a_fresh_broker_session_after_restart"
  # Test: src-tauri/src/server/tests.rs "resume_is_refused_when_the_broker_rejects_the_token"
  @FR-BRK-21
  Scenario: The day's broker session comes back after a restart
    Given the trader logged in to a broker today and restarted OpenAlgo
    When they sign in to OpenAlgo
    Then the broker session resumes and no broker login is needed
    But if the broker no longer accepts the session, the broker login is asked for

  # Source: src-tauri/src/services/broker_auth_service/resume.rs
  # Test: src-tauri/src/session/mod.rs "a_stored_session_ends_only_when_the_broker_says_so"
  # Test: src-tauri/src/brokers/common/session_refusal/tests.rs "a_documented_refusal_ends_the_session"
  # Test: src-tauri/src/brokers/common/session_refusal/tests.rs "an_outage_never_ends_the_session"
  @FR-BRK-21
  Scenario Outline: What becomes of a stored session the broker does not accept
    Given the trader logged in to a broker today and restarted OpenAlgo
    When they sign in to OpenAlgo and the broker <answers>
    Then the stored session is <result>

    Examples:
      | answers                                         | result                         |
      | says, with its own code, that it has ended      | ended, and its token is erased |
      | does not answer in time, or answers a 5xx error | kept for the next sign-in      |
      | refuses for a reason it does not name           | kept for the next sign-in      |

  # Source: src-tauri/src/session/mod.rs
  # Test: src-tauri/src/server/tests.rs "daily_boundary_ends_the_broker_session_at_three_ist"
  # Test: src-tauri/src/server/tests.rs "stale_token_is_not_resumed_even_without_the_scheduler"
  @FR-BRK-22
  Scenario: A broker session ends at 03:00 IST
    Given the trader logged in to an Indian broker yesterday
    Then the session is still there at 02:59 IST
    And it has ended at 03:00 IST
    And yesterday's session is not resumed after a restart either

  # Source: src-tauri/src/session/mod.rs
  # Test: src-tauri/src/session/mod.rs "a_sign_in_after_the_boundary_survives_a_late_poll"
  # Test: src-tauri/src/session/mod.rs "a_wake_from_sleep_keeps_the_sign_in_made_after_it"
  @FR-BRK-22
  Scenario: A login just after 03:00 is kept
    Given the computer slept across 03:00 IST
    When the trader logs in to the broker before OpenAlgo has checked the boundary
    Then the late check ends the old session only
    And the new session stays

  # Source: src-tauri/src/session/mod.rs
  # Test: src-tauri/src/session/mod.rs "a_crypto_session_has_no_daily_boundary"
  @FR-BRK-23
  Scenario: A crypto exchange stays connected overnight
    Given the trader is logged in to Delta Exchange
    When 03:00 IST passes
    Then the broker session goes on

  # Source: src-tauri/src/services/broker_auth_service/pending_revoke.rs
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "sec05_logout_ends_the_session_even_when_the_write_fails"
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "sec05b_a_failed_revoke_survives_a_restart"
  @FR-BRK-24
  Scenario: Logged out means logged out
    Given the database cannot be written
    When the trader logs out of the broker
    Then no order can use that broker session any more
    And after a restart the session is not resumed

  # -------------------------------------------------------- master contract

  # Source: src-tauri/src/services/master_contract_service.rs
  # Test: src-tauri/src/services/master_contract_service.rs "smart_rule_follows_the_web"
  @FR-BRK-25
  Scenario Outline: When a sign-in downloads the contract list
    Given the stored contract list is <stored>
    When the trader logs in to an Indian broker at 09:00 IST
    Then the contract list is <done>

    Examples:
      | stored                           | done              |
      | missing                          | downloaded        |
      | another broker's                 | downloaded        |
      | from yesterday                   | downloaded        |
      | from today at 07:30 IST          | downloaded        |
      | from today at 08:30 IST          | used as it is     |

  # Source: src-tauri/src/services/master_contract_service.rs
  # Test: src-tauri/src/services/master_contract_service/refresh_tests.rs "a_failed_download_keeps_them"
  # Test: src-tauri/src/services/master_contract_service/refresh_tests.rs "a_file_with_no_rows_keeps_them"
  # Test: src-tauri/src/services/master_contract_service/refresh_tests.rs "a_failed_insert_rolls_back_to_the_old_symbols"
  @FR-BRK-26
  Scenario Outline: A bad download does not empty the symbols
    Given yesterday's contract list of this broker is stored
    When today's download <fails>
    Then yesterday's symbols can still be searched

    Examples:
      | fails                 |
      | does not arrive       |
      | has no rows           |
      | cannot be written     |

  # Source: src-tauri/src/services/master_contract_service.rs
  # Test: src-tauri/src/services/master_contract_service.rs "a_stored_master_loads_only_for_its_owner"
  # Test: src-tauri/src/services/master_contract_service.rs "a_session_without_its_master_holds_no_other_brokers_symbols"
  @FR-BRK-27
  Scenario: A broker never trades on another broker's symbols
    Given the stored contract list came from broker A
    When the trader logs in to broker B
    Then broker A's symbols and tokens are not used
    And there are no symbols until broker B's list is loaded

  # Source: src-tauri/src/services/master_contract_service/cutoff_refresh.rs
  # Test: src-tauri/src/services/master_contract_service/cutoff_refresh/tests.rs "the_session_poll_refreshes_at_the_cutoff"
  # Test: src-tauri/src/services/master_contract_service/cutoff_refresh/tests.rs "the_poll_across_the_cutoff_refreshes_once"
  @FR-BRK-28
  Scenario: An early login gets the new contract list at 08:00 IST
    Given the trader logged in at 07:00 IST and the list was downloaded then
    When it is 08:00 IST
    Then the list is downloaded again, once
    And the trader stays logged in

  # Source: src-tauri/src/session/mod.rs
  # Test: src-tauri/src/session/mod.rs "a_crypto_master_refresh_does_not_interrupt_the_session"
  @FR-BRK-23 @FR-BRK-28
  Scenario: A crypto contract list is renewed when the UTC day turns
    Given the trader has been logged in to a crypto exchange since yesterday
    When the UTC day turns at 05:30 IST
    Then the contract list is downloaded once
    And the session is not interrupted

  # ---------------------------------------------------------------- symbols

  # Source: src-tauri/src/brokers/common/symbols.rs
  # Test: src-tauri/src/brokers/common/symbols.rs "both_directions_and_tokens"
  # Test: src-tauri/tests/it/broker_fyers_adapter.rs "books_cancel_all_close_all_and_open_position"
  @FR-BRK-29
  Scenario: Books speak OpenAlgo symbols
    Given the broker calls State Bank of India "SBIN-EQ"
    When an order for "SBIN" on NSE is placed
    Then the broker receives its own symbol
    And the order book, trade book and positions show "SBIN"

  # Source: src-tauri/src/brokers/common/master_contract.rs
  # Test: src-tauri/src/brokers/common/master_contract.rs "symbols_per_symbol_format_doc"
  @FR-BRK-30
  Scenario Outline: Contracts are named the same way for every broker
    When a contract list holds the <contract>
    Then its OpenAlgo symbol is <symbol>

    Examples:
      | contract                                        | symbol               |
      | BANKNIFTY future expiring 24 April 2024         | BANKNIFTY24APR24FUT  |
      | NIFTY 20800 call expiring 28 March 2024         | NIFTY28MAR2420800CE  |
      | VEDL 292.5 call expiring 25 April 2024          | VEDL25APR24292.5CE   |

  # --------------------------------------------------------- request limits

  # Source: src-tauri/src/brokers/common/ratelimit.rs
  # Test: src-tauri/src/brokers/common/ratelimit.rs "a_long_queue_refuses_new_requests_at_once"
  # Test: src-tauri/src/server/tests/broker_busy.rs "an_order_refused_by_the_pacer_answers_429"
  @FR-BRK-31
  Scenario: A full queue at the broker refuses instead of keeping the order waiting
    Given so many requests are queued that a new one's turn is more than 10 seconds away
    When a client places an order
    Then it is refused at once with status 429
    And nothing was sent to the broker

  # Source: src-tauri/src/brokers/common/ratelimit.rs
  # Test: src-tauri/src/brokers/fivepaisa/tests.rs "data_calls_never_queue_ahead_of_an_order"
  @FR-BRK-32
  Scenario: Quotes do not hold back an exit
    Given a long queue of quote requests at 5 Paisa
    When a position is closed
    Then the exit is sent without waiting for the quotes

  # Source: src-tauri/src/brokers/fyers/ratelimit.rs
  # Test: src-tauri/tests/it/broker_fyers_adapter.rs "the_daily_data_cap_refuses_before_sending_and_spares_orders"
  # Test: src-tauri/src/brokers/fyers/ratelimit.rs "published_limits_per_plan"
  # Test: src-tauri/src/server/tests/broker_config.rs "the_fyers_api_plan_is_listed_saved_applied_and_restored"
  @FR-BRK-33
  Scenario: The day's Fyers data requests are used up
    Given Fyers on the Standard plan
    And today's 5,000 market data requests have been sent
    When a client asks for a quote
    Then it is refused, saying the limit resets at midnight
    And nothing is sent to Fyers
    But requests for orders are counted apart and still go

  # Source: src-tauri/src/services/request_budget_service.rs
  # Test: src-tauri/src/services/request_budget_service.rs "a_restart_keeps_the_days_request_count"
  @FR-BRK-34
  Scenario: A restart does not forget how many requests were used
    Given 3 market data requests were sent to Fyers today
    When OpenAlgo is closed and opened again
    Then the day's count still stands at 3

  # Source: src-tauri/src/brokers/fyers/ratelimit.rs
  # Test: src-tauri/tests/it/broker_fyers_adapter.rs "a_retry_after_is_honoured_or_refused_never_shortened"
  # Test: src-tauri/tests/it/broker_fyers_adapter.rs "a_throttled_placement_is_retried_or_refused_never_uncertain"
  @FR-BRK-35
  Scenario: The broker says to slow down
    Given Fyers turns an order away and names a time to wait
    When that time fits into the request
    Then OpenAlgo waits all of it and sends the order again
    But when it does not fit, the order is refused as not sent
    And it is never reported as an order that may have been placed

  # Source: src-tauri/src/brokers/nubra/market_data_v2.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_v2/quotes.rs "an_unknown_symbol_is_an_error_and_not_a_zero_price"
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_v2/quotes.rs "a_request_holds_at_most_500_entries"
  @FR-BRK-36
  Scenario: A symbol Nubra does not know
    Given Nubra is connected
    When a client asks for the quotes of RELIANCE and a symbol Nubra no longer lists
    Then RELIANCE has its price
    And the other symbol carries an error that says what to do
    But never a price of 0

  # Source: src-tauri/src/brokers/nubra/market_data_v2.rs, src-tauri/src/brokers/nubra/master_contract.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_v2/quotes.rs "an_index_is_found_with_a_symbol_table_from_before"
  # Test: src-tauri/src/brokers/nubra/tests.rs "an_index_symbol_is_read_back_from_its_openalgo_symbol"
  @FR-BRK-36
  Scenario: A Nubra index after updating from an earlier version
    Given the symbol list was downloaded by version 1.0.14
    And NIFTYSMLCAP100 is an index Nubra lists under another name
    When a client asks for its quote before the next download
    Then it has its price

  # Source: src-tauri/src/brokers/nubra/history_v2.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_v2/history.rs "a_window_that_fails_fails_the_history"
  @FR-BRK-37
  Scenario: Part of a Nubra chart cannot be read
    Given a chart of four months, which takes three requests
    When Nubra does not answer the second one
    Then the chart says why it could not be read
    And no candles are shown with days missing between them

  # Source: src-tauri/src/brokers/nubra/timeseries.rs
  # Test: src-tauri/src/brokers/nubra/timeseries/tests.rs "a_long_history_leaves_room_for_other_charts_and_for_quotes"
  @FR-BRK-37
  Scenario: A long Nubra chart does not hold up a short one
    Given a chart that takes 100 history requests is loading
    When another chart is opened
    Then it is read without waiting
    And quotes of futures still get their open interest

  # Source: src-tauri/src/brokers/nubra/timeseries.rs, src-tauri/src/brokers/nubra/market_data_v2.rs
  # Test: src-tauri/src/brokers/nubra/timeseries/tests.rs "polled_quotes_leave_requests_for_charts"
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_v2/quotes.rs "a_future_without_open_interest_is_not_asked_for_with_every_quote"
  @FR-BRK-37
  Scenario: Polled Nubra quotes do not hold up a chart
    Given a client asks for the quote of a future again and again
    When a chart is opened
    Then it is read without waiting

  # Source: src-tauri/src/brokers/nubra/streaming/stream.rs, src-tauri/src/brokers/nubra/streaming/closes.rs
  # Test: src-tauri/tests/it/feed_corpus/nubra.rs "equity_quote_and_ltp"
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_feed.rs "prices_and_the_previous_close_make_the_quote"
  @FR-BRK-38
  Scenario: A live Nubra quote is made of several updates
    Given a client streams the quote of RELIANCE from Nubra
    When Nubra sends its price, then its volume, then the day's open, high and low
    Then each quote carries everything known so far
    And the previous close, which Nubra does not stream
    But a price older than the last one changes nothing

  # Source: src-tauri/src/brokers/nubra/streaming/stream.rs
  # Test: src-tauri/tests/it/feed_corpus/nubra.rs "quote_new_day"
  @FR-BRK-38
  Scenario: A Nubra stream that runs past midnight
    Given a client streams the quote of RELIANCE from Nubra
    When the first prices of the next day arrive
    Then yesterday's volume, open, high, low and previous close are gone from the quote
    And the new previous close follows

  # Source: src-tauri/src/brokers/nubra/streaming/market.rs
  # Test: src-tauri/tests/it/feed_corpus/nubra.rs "book_first_after_reconnect"
  @FR-BRK-38
  Scenario: Nubra drops the live connection
    Given a client streams the market depth of RELIANCE from Nubra
    When the connection drops and OpenAlgo connects again
    Then every symbol is asked for again
    And nothing from before the drop is shown as current
    And the first market depth after it has the new price

  # Source: src-tauri/src/brokers/nubra/streaming/closes.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_feed.rs "prices_do_not_repeat_a_failed_read_of_closes"
  # Test: src-tauri/src/brokers/nubra/streaming/closes/tests.rs "prices_do_not_end_the_wait_after_a_failed_read"
  @FR-BRK-38
  Scenario: Nubra does not answer for the previous close
    Given a client streams the quote of RELIANCE from Nubra
    And the previous close could not be read
    When more prices arrive
    Then they reach the client without it
    And Nubra is not asked for it again before a minute has passed

  # Source: src-tauri/src/brokers/nubra/streaming/mod.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_feed.rs "a_socket_nubra_does_not_name_is_not_opened"
  @FR-BRK-39
  Scenario: Nubra gives no address for its live feed
    Given Nubra is connected
    When Nubra's answer names no address for live prices or order updates
    Then OpenAlgo opens no connection and sends the session token nowhere
    And it asks Nubra for the address again later

  # Source: src-tauri/src/brokers/nubra/streaming/mod.rs, src-tauri/src/brokers/nubra/streaming/market.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_feed.rs "a_refused_session_waits_for_the_next_login"
  @FR-BRK-39
  Scenario: Nubra ends the session of a live feed
    Given a client streams prices from Nubra
    When Nubra refuses the session
    Then the feed stops and tells the trader to log in to Nubra again
    And OpenAlgo does not connect with the refused session again

  # Source: src-tauri/src/brokers/nubra/streaming/mod.rs
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_feed.rs "a_passing_refusal_does_not_end_the_feeds"
  # Test: src-tauri/tests/it/brokers_direct_batch_b/nubra_feed.rs "a_session_refused_every_time_waits_for_the_next_login"
  @FR-BRK-39
  Scenario: Nubra refuses the address of its live feed once
    Given the live connection to Nubra has dropped
    When Nubra refuses to name the address and gives it when asked again
    Then OpenAlgo connects and prices go on

  # Source: src-tauri/src/brokers/firstock/history.rs
  # Test: src-tauri/src/brokers/firstock/history/tests.rs "a_refused_range_is_an_error_and_not_a_gap"
  # Test: src-tauri/src/brokers/firstock/history/tests/seconds.rs "a_failed_window_is_an_error_and_not_a_day_with_a_hole"
  @FR-BRK-40
  Scenario: Part of a Firstock chart cannot be read
    Given a chart that takes several requests at Firstock
    When Firstock refuses one of them
    Then the chart says what Firstock answered
    And no candles are shown with a gap between them

  # Source: src-tauri/src/brokers/firstock/history.rs
  # Test: src-tauri/src/brokers/firstock/history/tests.rs "a_daily_candle_is_dated_the_day_it_traded"
  # Test: src-tauri/src/brokers/firstock/history/tests.rs "todays_daily_candle_comes_from_the_quote_once_the_market_opens"
  # Test: src-tauri/src/brokers/firstock/history/tests.rs "contract_candles_are_built_from_minutes_with_the_last_open_interest"
  @FR-BRK-40
  Scenario: The candles of a Firstock chart
    Given Firstock is connected during the session
    When a daily chart is opened
    Then each candle has the date it traded, today's included
    And a 5 minute candle of a future has the open interest of its last minute

  # Source: src-tauri/src/brokers/firstock/order_stream.rs
  # Test: src-tauri/src/brokers/firstock/order_stream/tests.rs "a_fill_without_a_price_is_priced_from_the_order_book"
  # Test: src-tauri/tests/it/feed_corpus/firstock.rs "order_fill_priced_from_the_book"
  @FR-BRK-41
  Scenario: Firstock reports a fill without its price
    Given a market order at Firstock
    When the live update says it is complete and names no price
    Then the client receives the average price of the order book
    And never a fill at 0 while the book has the price

  # Source: src-tauri/src/brokers/firstock/master_contract.rs, src-tauri/src/db/sqlite/symbol.rs
  # Test: src-tauri/src/brokers/firstock/master_contract/tests.rs "shares_of_every_series_and_indices_are_eq"
  # Test: src-tauri/src/db/sqlite/symbol.rs "a_stored_firstock_master_is_corrected_in_place"
  @FR-BRK-42
  Scenario: A Firstock contract list of an earlier version
    Given a list stored with the type BE for a share and INDEX for an index
    When the new version starts
    Then both have the type EQ
    And nothing is downloaded for it
