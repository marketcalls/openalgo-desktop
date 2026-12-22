Feature: Promises that hold across the whole app
  The desktop takes the place of OpenAlgo web for one trader: the same answers,
  on the trader's own machine, all day long.

  # Source: src-tauri/src/server/routes/
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-CORE-01
  Scenario: Answers recorded from OpenAlgo web are given by the desktop too
    Given the requests and answers recorded from a live OpenAlgo web
    When each request is sent to the desktop in the recorded order
    Then each error has the recorded status and body
    And each success has the recorded status, keys, value types and values
    And only the fields and web defects declared with a reason differ

  # Source: src-tauri/src/server/routes/
  # Test: src-tauri/tests/it/api_v1_inventory.rs "every_web_endpoint_is_served_or_named_as_not_served"
  @FR-CORE-02
  Scenario: No endpoint of the web is missing without a reason
    Given the list of the web's /api/v1 endpoints
    When each is called on the desktop
    Then it is served, or it is listed as not served with the reason

  # Source: src-tauri/src/feed/server/
  # Test: src-tauri/tests/it/feed_conformance.rs "transcripts_against_the_running_app"
  @FR-CORE-03
  Scenario: The feed answers recorded sessions of the web's feed
    Given WebSocket sessions recorded from OpenAlgo web
    When a client sends the recorded messages to the desktop's feed
    Then the desktop answers with the recorded messages

  # Source: src-tauri/src/mcp/mod.rs
  # Test: src-tauri/tests/it/mcp_contract.rs "every_web_tool_is_registered_with_the_same_descriptor"
  @FR-CORE-04
  Scenario: MCP tools look the same to an AI client
    Given the tool list of OpenAlgo web's MCP server
    When an AI client asks the desktop for its tools
    Then each has the web's name, description and inputs

  # Source: src-tauri/src/config.rs
  # Test: src-tauri/src/config.rs "redirect_url_matches_web_convention"
  @FR-CORE-05
  Scenario: Broker redirect addresses are the web's without any setting
    Given a new installation where nothing was set
    When the trader copies the redirect URL for their broker
    Then it is http://127.0.0.1:5000/<broker>/callback, as on OpenAlgo web

  # Source: src-tauri/src/error.rs
  # Test: src-tauri/src/error.rs "technical_errors_do_not_leak"
  # Test: src-tauri/src/error.rs "key_and_os_errors_never_reach_an_answer"
  @FR-CORE-06
  Scenario: A technical error reaches the log, not the trader
    Given a request that fails on a database, file or key error
    When the app answers
    Then the answer is a plain sentence
    And it carries no query, file path or key name

  # Source: src-tauri/src/error.rs
  # Test: src-tauri/src/error.rs "technical_errors_do_not_leak"
  @FR-CORE-06
  Scenario: The broker's own reason is passed on
    When the broker refuses a request with "Insufficient funds"
    Then the trader reads "Insufficient funds"

  # Source: src-tauri/src/cache.rs
  # Test: src-tauri/src/cache.rs "bounded_and_expiring"
  @FR-CORE-07
  Scenario: A full cache drops what expires first
    Given a cache that holds three entries for 60 seconds
    When ten entries are stored one after another
    Then the three newest are kept
    And none is served after its 60 seconds

  # Source: src-tauri/src/cache.rs
  # Test: src-tauri/src/server/tests/evals_security.rs "every_cache_is_in_the_inventory"
  @FR-CORE-07
  Scenario: A cache nobody listed is refused
    When a change adds a cache without its row in docs/port/no-keychain.md
    Then the test suite fails

  # Source: src-tauri/tests/it/soak.rs
  # Test: src-tauri/tests/it/soak.rs "soak_session_cycles_hold_descriptors_rss_and_tasks_flat"
  @FR-CORE-08 @scheduled
  Scenario: Many trading sessions leave nothing behind
    Given a broker session, a price feed, an API client and a browser
    When the trader signs in, trades, loses the connection, recovers and signs out 150 times
    Then no background task, subscription or socket of a session is left
    And open files and memory stay within the test's bounds

  # Source: src-tauri/src/scalping/monitor/
  # Source: src-tauri/src/strategy/
  # Test: src-tauri/tests/it/perf/tick_to_risk.rs "scalping_monitor_tick_to_decision_p99_under_50ms"
  # Test: src-tauri/tests/it/perf/tick_to_risk.rs "strategy_module_tick_to_decision_p99_under_50ms"
  @FR-CORE-09 @scheduled
  Scenario Outline: A stop is decided soon after its price arrives
    Given 1,000 subscribed symbols and 2,000 prices a second
    When a price crosses a level that <owner> watches
    Then in 99 of 100 cases the decision is made within 50 ms

    Examples:
      | owner                 |
      | the scalping terminal |
      | the strategy module   |

  # Source: src-tauri/src/services/order_reconciler/
  # Test: src-tauri/tests/it/perf/reconnect.rs "order_socket_reconnect_to_book_reconciled_under_5s"
  @FR-CORE-10 @scheduled
  Scenario: Orders filled during a disconnect are known within seconds
    Given an exit order working at the broker
    When the broker's order connection drops and comes back
    Then the order book is reconciled within 5 seconds of the reconnect

  # Source: src-tauri/src/db/sqlite/
  # Test: src-tauri/tests/it/perf/sqlite_wait.rs "order_path_sqlite_wait_p99_under_20ms_while_historify_imports"
  @FR-CORE-11 @scheduled
  Scenario: An import does not hold an order back
    Given Historify is importing price history
    When orders are placed
    Then in 99 of 100 cases an order waits under 20 ms for the database

  # Source: src-tauri/src/events/
  # Test: src-tauri/tests/it/perf/event_burst.rs "critical_events_have_zero_drops_under_a_10x_burst"
  @FR-CORE-12 @scheduled
  Scenario: A burst loses no order, position or risk event
    When events arrive at ten times the usual rate
    Then every order, position and risk event is delivered
    And prices that had to be skipped are counted and shown on the Health page

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/tests/it/perf/disk_growth.rs "monitoring_tables_stay_bounded_and_growth_is_reported"
  @FR-CORE-13 @scheduled
  Scenario: Monitoring does not fill the disk
    Given more traffic, latency and health records than the tables may hold
    When the app trims them
    Then each table is back within its limit
    And the database sizes are shown on the Health page
