Feature: Health, diagnostics and logs
  The trader sees whether OpenAlgo is well, what it missed and why a request
  failed, and no log ever holds a secret.

  # Source: src-tauri/src/services/health_service.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "health_sampler_endpoints_and_alerts"
  @FR-APP-25
  Scenario: Health measures the app itself
    Given OpenAlgo is running
    When the trader opens the Health page
    Then it shows open files, memory, database connections, the feed and threads
    And the size of all four databases
    And the figures can be exported

  # Source: src-tauri/src/services/health_service.rs
  # Test: src-tauri/src/services/health_service.rs "resolve_is_offered_only_where_nothing_resolves_it"
  # Test: src/pages/HealthMonitor.test.tsx "resolves an alert only the trader settles, and offers no Resolve on one OpenAlgo clears"
  @FR-APP-25
  Scenario: An alert is resolved by whoever can settle it
    Given an alert about open files and one about records that were not saved
    When the trader opens the Health page
    Then Resolve is offered on the records alert only
    And the open-files alert ends by itself once the number falls

  # Source: src-tauri/src/services/health_service.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "health_status_is_unknown_without_a_fresh_sample"
  # Test: src/pages/HealthMonitor.test.tsx "shows UNKNOWN with the reason and the age when the server says the sample is stale"
  @FR-APP-26
  Scenario Outline: An old measurement is not a pass
    Given the latest health sample <state>
    When the trader opens the Health page
    Then the status is UNKNOWN with the reason

    Examples:
      | state                |
      | does not exist yet   |
      | is three minutes old |
      | cannot be read       |

  # Source: src/pages/HealthMonitor.tsx
  # Test: src/pages/HealthMonitor.test.tsx "keeps a FAIL it last read, with when it was read, when a refresh fails"
  # Test: src/pages/HealthMonitor.test.tsx "keeps the health figures and checks on screen, UNKNOWN and marked, when a refresh fails"
  @FR-APP-26
  Scenario: A refresh that fails hides nothing
    Given the Health page shows FAIL
    When the next refresh fails
    Then the page still shows FAIL, with the time it was read
    And it says that the figures could not be refreshed

  # Source: src-tauri/src/services/health_service.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "health_shows_market_data_its_readers_skipped"
  # Test: src/components/desktop/health/AppHealthCards.test.tsx "still shows the prices a stop missed after the feed reconnected"
  @FR-APP-27
  Scenario: Prices a stop missed stay visible
    Given scalping protection skipped 7 prices from the broker's feed
    When the feed reconnects
    Then Health still says that 7 prices were missed since OpenAlgo started
    And the market data check is a warning

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/src/services/monitor.rs "a_failed_batch_is_tried_again_and_what_still_fails_is_counted"
  # Test: src/pages/HealthMonitor.test.tsx "draws the app checks the sample carries, with a warning where something was missed"
  @FR-APP-27
  Scenario: Records that could not be saved are counted
    Given a log entry that fails to save twice
    When the trader opens the Health page
    Then it says how many records were not saved

  # Source: src/pages/HealthMonitor.tsx
  # Test: src/pages/HealthMonitor.test.tsx "lists held orders and marks one not placed after confirmation"
  @FR-APP-27
  Scenario: The trader settles an order the broker never confirmed
    Given an order whose outcome the broker never confirmed
    When the trader opens the Health page
    Then the order is listed under Unconfirmed Orders
    When they choose Not placed and confirm
    Then the order is marked as not placed

  # Source: src/components/desktop/health/FeedConnectionsCard.tsx
  # Test: src/components/desktop/health/FeedConnectionsCard.test.tsx "says when and why a feed last reconnected, and how often it did"
  # Test: src/components/desktop/health/FeedConnectionsCard.test.tsx "tells the trader to log in again when the broker refused the feed"
  @FR-APP-27
  Scenario: Health says why the broker's feed dropped
    Given a broker feed that reconnected two minutes ago because it went quiet
    When the trader opens the Health page
    Then it says when it reconnected, why, and how often it has
    When the broker refuses the feed
    Then the page asks the trader to log in to the broker again

  # Source: src/components/desktop/health/AppHealthCards.tsx
  # Test: src-tauri/tests/it/webui_monitoring.rs "health_shows_each_databases_growth_over_the_monitoring_window"
  # Test: src/components/desktop/health/AppHealthCards.test.tsx "shows each data file with its size and growth per day"
  @FR-APP-28
  Scenario: The trader sees how fast the data grows
    Given two days of health samples
    When the trader opens the Health page
    Then each database shows its size and its growth a day
    And no daily rate is guessed from a few hours

  # Source: src-tauri/src/server/routes/admin.rs
  # Test: src-tauri/tests/it/webui_admin.rs "system_info_diagnostics_and_report_have_no_secrets"
  @FR-APP-29
  Scenario: A report for a support request holds no key
    Given a signed-in trader with an API key
    When they run the checks and download the report on Diagnostics
    Then the report shows the version, the system and the databases
    And the API key is not in it

  # Source: src-tauri/src/server/routes/admin.rs
  # Test: src-tauri/tests/it/webui_admin.rs "diagnostics_show_the_market_data_stream_of_a_broker_session"
  @FR-APP-29
  Scenario: The checks say what to do about market data
    Given a broker session whose market data is not connected
    When the trader runs the checks
    Then the line about market data tells them to sign in to the broker again if it lasts

  # Source: src/pages/admin/Diagnostics.tsx
  # Test: src/pages/admin/Diagnostics.test.tsx "tells a Raspberry Pi user the desktop app does not support it and to use OpenAlgo web"
  @FR-APP-29
  Scenario: Diagnostics on a Raspberry Pi
    Given OpenAlgo runs on a Raspberry Pi
    When the trader opens Diagnostics
    Then the page says that the Pi is not supported and points to OpenAlgo web

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "traffic_logger_records_requests_without_queries_or_bodies"
  # Test: src-tauri/src/services/monitor.rs "webhook_secrets_never_reach_the_traffic_log"
  @FR-APP-30 @FR-APP-32
  Scenario: The traffic log keeps the route, not the secret
    Given a request with a token in its query and an alert at a webhook address
    When the trader opens the traffic log
    Then both requests are listed with their status and duration
    And neither the query nor the webhook's secret is there

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "the_traffic_log_says_why_a_request_was_refused"
  @FR-APP-30
  Scenario: The traffic log says why a request was refused
    Given an API client that sends a wrong key, then no key at all
    When the trader opens the traffic log
    Then the first shows "Invalid openalgo apikey"
    And the second names the missing field

  # Source: src-tauri/src/services/latency_service.rs
  # Test: src/pages/monitoring/LatencyDashboard.test.tsx "opens on orders and reports only orders as orders"
  # Test: src-tauri/tests/it/webui_monitoring.rs "the_latency_routes_answer_one_group_at_a_time"
  @FR-APP-31
  Scenario: The latency page is about orders first
    Given 3 orders and 2,604 market data calls
    When the trader opens the latency page
    Then it reports 3 orders
    And market data is a group of its own to choose

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/src/services/monitor.rs "latency_times_split_broker_time_from_the_platform"
  @FR-APP-31
  Scenario: Slow broker or slow app
    Given an order that took 150 ms, of which the broker took 100 ms
    Then the latency log shows 100 ms for the broker and 50 ms for OpenAlgo

  # Source: src-tauri/src/security/secret.rs
  # Test: src-tauri/src/server/tests/evals_security.rs "planted_secrets_stay_out_of_files_rows_and_answers"
  # Test: src-tauri/src/security/secret.rs "debug_and_display_are_redacted"
  @FR-APP-32
  Scenario: Secrets reach no file, log or answer in clear text
    Given a broker secret, a broker token, a wrong password and a wrong API key
    When the trader and an API client use OpenAlgo with them
    Then none of the four is in any answer, any log or any file of the data folder

  # Source: src-tauri/src/startup.rs
  # Test: src-tauri/src/websocket/manager/tests.rs "mstock_socket_address_never_reaches_the_log"
  @FR-APP-32
  Scenario: A broker's socket address with keys in it is not logged
    Given a broker whose feed address carries the key and the token
    When the feed connects, is refused or drops
    Then neither value is in the log

  # Source: src-tauri/src/services/error_log.rs
  # Test: src-tauri/tests/it/webui_admin.rs "client_errors_are_sanitized_listed_counted_grouped_and_bounded"
  # Test: src/utils/errorReporter.test.ts "redacts sensitive query values and fragments from current-page reports"
  @FR-APP-32
  Scenario: A browser error is cleaned before it is kept
    Given a page whose address carries a sign-in code
    When an error on it is reported
    Then the error is listed on Diagnostics without the code
    And the same error three times is one line with a count of 3

  # Source: src-tauri/src/db/sqlite/monitor/mod.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "health_samples_and_traffic_are_bounded_by_retention"
  # Test: src-tauri/src/db/sqlite/monitor/mod.rs "purge_bounds_every_table_by_age_and_cap"
  @FR-APP-33
  Scenario: Logs do not grow without end
    Given more than 100,000 logged requests and health samples from ten days ago
    When the regular clean-up has run
    Then at most 100,000 requests are kept
    And samples older than 7 days are gone

  # Source: src-tauri/src/server/routes/log.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "monitoring_routes_need_the_user_and_writes_need_csrf"
  # Test: src-tauri/tests/it/webui_monitoring.rs "order_log_pages_filters_and_exports_without_the_key"
  @FR-APP-33
  Scenario: Logs are the trader's own
    Given a browser that is not signed in
    When it asks for a log, the health figures or an export
    Then it is refused
    And the signed-in trader's export of the order log holds no API key

  # Source: src/config/navigation.ts
  # Test: src/config/navigation.test.ts "holds the seven groups in the order the rail shows them"
  # Test: src/config/navigation.test.ts "lists every navbar and profile menu entry, and Docs, exactly once"
  # Test: src/config/navigation.test.ts "has the correct order: Dashboard, Orderbook, Positions, Trading"
  # Test: src/components/layout/AppChrome.test.tsx "opens the grouped menu sheet from the bottom bar Menu button"
  @FR-APP-34
  Scenario: The menu on a computer and on a phone
    Given a signed-in trader
    When they open OpenAlgo on a computer
    Then the side menu lists every page once, in seven groups
    When they open it on a phone
    Then Dashboard, Orderbook, Positions and Trading are at the bottom
    And the Menu button beside them opens the same groups

  # Source: src/hooks/useAccountMenu.ts
  # Test: src/components/layout/AppChrome.test.tsx "holds only the account pages beside the rail, which lists every page"
  # Test: src/components/layout/AppChrome.test.tsx "changes with the navigation style, and hides what the broker does not have"
  @FR-APP-34
  Scenario: The account menu does not repeat the side menu
    Given a signed-in trader with the side menu on the screen
    When they open the menu under their initial
    Then it holds Profile, API Key, Connected devices, Check for Updates and Logout
    When they choose the Top bar style
    Then it also lists every page the bar has no tab for

  # Source: src/components/layout/SideRail.tsx
  # Test: src/components/layout/AppChrome.test.tsx "hides Holdings for a crypto broker, as the profile menu does"
  # Test: src/components/layout/AppChrome.test.tsx "lists Leverage only for a broker with leverage_config"
  @FR-APP-34
  Scenario: Pages the broker has no use for are not in the menu
    Given a trader signed in to a crypto broker with leverage settings
    When they open the side menu
    Then Leverage is listed
    And Holdings is not

  # Source: src/components/layout/AppChrome.tsx
  # Test: src/components/layout/AppChrome.test.tsx "starts folded below 1280 and opens on the toggle"
  # Test: src/components/layout/AppChrome.test.tsx "keeps the fold the trader chose when the frame is drawn again"
  @FR-APP-37
  Scenario: The side menu stays as the trader left it
    Given a screen narrower than 1280 pixels
    When the trader opens OpenAlgo
    Then the side menu shows its icons only
    When they open it and go to another page
    Then it is still open

  # Source: src/lib/scrollbars.ts
  # Test: e2e/scrollbars.spec.ts "the page's scrollbar shows while it scrolls and hides again"
  # Test: src/lib/scrollbars.test.ts "shows the page's own bar while the mouse is at the edge of the window"
  # Test: e2e/scrollbars.spec.ts "a mouse at the edge finds a hidden scrollbar and keeps it"
  @FR-APP-39
  Scenario: A scroll bar shows only while it is in use
    Given a page longer than the window
    When the trader scrolls it
    Then its scroll bar shows
    And it is hidden again a moment later, without moving the page
    When they rest the mouse on its place at the edge
    Then it shows for as long as the mouse is there

  # Source: src/components/layout/AppChrome.tsx
  # Test: src/components/layout/AppChrome.test.tsx "draws the classic navbar row and no rail in the top bar style"
  # Test: src/components/layout/AppChrome.test.tsx "draws the side rail and no row of tabs in the rail style"
  @FR-APP-38
  Scenario: The menu along the top instead of the side
    Given a trader who chose the top bar under Profile, Theme, Navigation
    When they open a page
    Then the menu is along the top
    And there is no side menu

  # Source: src/stores/themeStore.ts
  # Test: src/stores/themeStore.darkVariant.test.ts "covers Analyzer mode, whose palette is always dark"
  @FR-APP-35
  Scenario Outline: Analyzer mode looks the same in both themes
    Given the trader uses the <theme> theme
    When they switch to analyzer mode
    Then the page is drawn in the analyzer's dark palette

    Examples:
      | theme |
      | light |
      | dark  |
