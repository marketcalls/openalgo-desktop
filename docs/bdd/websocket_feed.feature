Feature: The live price feed on port 8765
  The app's own pages, the OpenAlgo SDK, spreadsheets and a phone receive live
  prices and order updates over one WebSocket, as from OpenAlgo web.

  Background:
    Given the app is unlocked and a broker is connected

  # Source: src-tauri/src/feed/server/mod.rs
  # Test: src-tauri/tests/it/feed_conformance.rs "transcript_01_connect_auth_subscribe_flow"
  @FR-MKT-21 @FR-MKT-27
  Scenario: Sign in, subscribe and receive prices
    When a client connects and sends its API key
    Then the feed answers that authentication was successful and names the broker
    When the client subscribes to RELIANCE on NSE in Quote mode
    Then the feed acknowledges RELIANCE
    And price frames of RELIANCE follow

  # Source: src-tauri/src/feed/server/mod.rs
  # Test: src-tauri/tests/it/feed_conformance.rs "transcript_04_auth_grace_timeout"
  # Test: src-tauri/tests/it/feed_conformance.rs "auth_timer_stops_only_on_successful_auth"
  @FR-MKT-21
  Scenario: A client that never signs in is let go
    When a client connects and sends no valid API key for 15 seconds
    Then the feed closes the connection with code 4401

  # Source: src-tauri/src/feed/server/session.rs
  # Test: src-tauri/tests/it/feed_conformance.rs "transcript_02_subscribe_before_auth"
  @FR-MKT-21
  Scenario: Subscribing before signing in is refused
    When a client subscribes without having signed in
    Then the feed answers with the error NOT_AUTHENTICATED
    And no price is sent

  # Source: src-tauri/src/feed/server/mod.rs
  # Test: src-tauri/tests/it/feed_app.rs "authenticated_clients_are_closed_when_their_authentication_ends"
  # Test: src-tauri/tests/it/feed_app.rs "new_broker_credentials_close_only_the_clients_authenticated_before"
  @FR-MKT-22
  Scenario Outline: A client is closed when what it signed in with ends
    Given a client is signed in
    When <event>
    Then the client is told that its sign-in has ended
    And it is closed with code 4401
    And it can sign in again with the current key

    Examples:
      | event                                  |
      | the trader regenerates the API key     |
      | the broker session ends                |
      | the trader logs in to the broker again |

  # Source: src/lib/MarketDataManager.ts
  # Test: src/lib/MarketDataManager.test.ts "signs in with the current key and its symbols after the feed ends a replaced one"
  # Test: src/lib/MarketDataManager.test.ts "stays closed when the page disconnected before the feed closed it"
  # Test: src/lib/MarketDataManager.test.ts "stays closed after the clean close $code \"$reason\""
  # Test: src/lib/MarketDataManager.test.ts "knows the close by the code and reason the feed gives"
  @FR-MKT-48
  Scenario Outline: What an open page does when the feed closes its connection
    Given a page shows live prices
    When <event>
    Then the page <does>

    Examples:
      | event                                                 | does                                                        |
      | the trader regenerates the API key                    | signs in with the new key and shows the same symbols again  |
      | the trader logs in to the broker again                | signs in again and shows the same symbols                   |
      | the trader leaves the page, then the feed closes it   | stays disconnected                                          |
      | the feed closes it because it never signed in         | stays disconnected                                          |

  # Source: src-tauri/src/websocket/manager.rs
  # Test: src-tauri/src/server/tests/apikey_page.rs "a_new_key_takes_no_price_from_openalgo_itself"
  @FR-MKT-22
  Scenario: A new API key takes no price from stops, strategies and Sandbox orders
    Given OpenAlgo itself follows the price of SBIN
    When the trader regenerates the API key
    Then OpenAlgo still holds SBIN, and its next price arrives

  # Source: src-tauri/src/feed/auth.rs
  # Test: src-tauri/tests/it/feed_app.rs "failed_feed_keys_are_counted_like_api_keys"
  @FR-MKT-23
  Scenario: Guessing keys on the feed spends the same budget as on the API
    Given a caller has sent wrong keys until its failure budget is spent
    When it sends one more wrong key
    Then the connection is closed with code 4401
    But a client at the same address with the right key is let in

  # Source: src-tauri/src/feed/auth.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "locked_before_sign_in_and_after_logout_every_surface_refuses"
  @FR-MKT-24
  Scenario: The feed is locked with the app
    Given nobody has signed in to OpenAlgo since it started
    When a client sends a valid API key
    Then the sign-in is refused because OpenAlgo is locked

  # Source: src-tauri/src/feed/server/mod.rs
  # Test: src-tauri/tests/it/feed_behaviour.rs "s10_browser_pages_from_other_sites_cannot_open_the_feed"
  @FR-MKT-25
  Scenario: Another web site cannot read the trader's prices
    Given the trader has a page of another site open in the browser
    When that page tries to open the feed
    Then the handshake is refused with HTTP 403

  # Source: src-tauri/src/device_auth/socket.rs
  # Test: src-tauri/src/server/tests/device_feed.rs "an_access_token_signs_the_socket_in_and_its_scopes_allow_streaming"
  # Test: src-tauri/src/server/tests/device_feed.rs "a_device_is_held_to_its_scopes_and_the_action_table"
  @FR-MKT-26
  Scenario: A phone does only what it was allowed
    Given a phone with permission to read the account but not market data
    When it signs in to the feed with its access token
    Then it may subscribe to order updates
    But a price subscription is refused with NOT_PERMITTED

  # Source: src-tauri/src/device_auth/socket.rs
  # Test: src-tauri/src/server/tests/device_feed.rs "a_sign_out_or_the_switch_turned_off_closes_the_device_4403"
  @FR-MKT-26
  Scenario: A phone signed out loses its prices at once
    Given two phones and an SDK program are streaming
    When the trader signs one phone out on Connected Devices
    Then that phone is closed with code 4403
    And the other phone and the program keep streaming

  # Source: src-tauri/src/feed/server/session.rs
  # Test: src-tauri/tests/it/feed_app.rs "app_auth_uses_the_stored_api_key_and_broker_session"
  # Test: src-tauri/tests/it/feed_bridge.rs "an_exchange_the_feed_does_not_stream_is_refused_per_item"
  @FR-MKT-27
  Scenario: One bad instrument in a list
    When a client subscribes to a known and an unknown symbol together
    Then the known one is acknowledged
    And the unknown one carries its own error

  # Source: src-tauri/src/feed/bridge/apply.rs
  # Test: src-tauri/tests/it/feed_bridge.rs "a_subscribe_the_broker_refuses_after_sending_is_the_items_error"
  # Test: src-tauri/tests/it/feed_lifecycle.rs "a_refused_mode_makes_the_request_partial"
  @FR-MKT-28
  Scenario: A subscribe the broker refuses is not acknowledged
    Given the broker's feed refuses one of two instruments
    When a client subscribes to both
    Then the answer is "partial"
    And the refused instrument carries the broker's reason

  # Source: src-tauri/src/feed/bridge.rs
  # Test: src-tauri/tests/it/feed_app.rs "a_session_without_a_live_feed_says_so_for_each_item"
  @FR-MKT-28
  Scenario: A broker without a live feed
    Given the broker session has no live feed
    When a client subscribes to an instrument
    Then that instrument's answer says that no live feed is available

  # Source: src-tauri/src/feed/registry.rs
  # Test: src-tauri/tests/it/feed_lifecycle.rs "a_tick_before_the_reply_waits_for_it"
  @FR-MKT-29
  Scenario: The answer comes before the first price
    Given an instrument whose first price arrives before the broker's answer
    When a client subscribes to it
    Then the client receives the acknowledgement first
    And then the price

  # Source: src-tauri/src/feed/refusals.rs
  # Test: src-tauri/tests/it/feed_capacity.rs "a_depth_the_brokers_web_adapter_refuses_is_refused"
  # Test: src-tauri/tests/it/feed_behaviour.rs "any_whole_number_depth_is_taken_as_the_web_takes_it"
  @FR-MKT-30
  Scenario Outline: Asking for a number of depth levels
    Given the connected broker is <broker>
    When a client subscribes in Depth mode with depth <depth>
    Then <answer>

    Examples:
      | broker    | depth  | answer                                       |
      | Zerodha   | 20     | it is acknowledged                           |
      | Angel One | 20     | it is refused because the depth must be 5    |
      | Zerodha   | "deep" | it is refused because it is no whole number  |

  # Source: src-tauri/src/feed/registry.rs
  # Test: src-tauri/src/feed/fanout_tests.rs "a_5_and_a_20_holder_each_get_books_at_their_own_depth"
  # Test: src-tauri/src/feed/protocol/market/tests.rs "each_depth_holder_gets_only_books_at_its_own_depth"
  @FR-MKT-30
  Scenario: Two clients at different depths
    Given one client holds 5 levels and another 20 levels of the same stock
    When the broker sends a 5-level and a 20-level book
    Then each client receives only the book of the depth it asked for

  # Source: src-tauri/src/feed/bridge.rs
  # Test: src-tauri/tests/it/feed_bridge.rs "feed_client_to_broker_and_back_through_the_manager"
  # Test: src-tauri/tests/it/feed_lifecycle.rs "two_clients_release_at_the_broker_only_with_the_last"
  @FR-MKT-31
  Scenario: Several clients share one broker subscription
    Given two clients are subscribed to SBIN
    When one of them unsubscribes
    Then the other still receives prices
    And the broker is told to stop only when the second one leaves too

  # Source: src-tauri/src/feed/orders.rs
  # Test: src-tauri/tests/it/feed_behaviour.rs "order_update_fans_out_from_the_event_bus"
  @FR-MKT-32
  Scenario: Order updates for those who asked
    Given one client sent "subscribe_orders" and another did not
    When an order changes its status
    Then only the first client receives an order update

  # Source: src-tauri/src/feed/protocol/market.rs
  # Test: src-tauri/src/feed/protocol/market/tests.rs "an_unknown_field_is_left_out_and_a_known_zero_sent"
  # Test: src-tauri/src/feed/protocol/market/tests.rs "a_depth_frame_never_invents_oi"
  @FR-MKT-33
  Scenario: A field the broker did not send is absent, not zero
    Given the broker sent no open price and a volume of 0
    When the price frame goes out
    Then the frame has no open price
    And its volume is 0

  # Source: src-tauri/src/feed/bridge/snapshot.rs
  # Test: src-tauri/src/feed/bridge/snapshot/tests.rs "a_partial_packet_keeps_the_quote_it_did_not_repeat"
  @FR-MKT-34
  Scenario: A packet with only the last price keeps the day's range
    Given a full quote with an open of 480 and a volume arrived
    When the broker sends a packet with only a new last price
    Then the next frame carries the new price
    And the open and the volume from before

  # Source: src-tauri/src/feed/bridge.rs
  # Test: src-tauri/src/feed/bridge.rs "a_packet_without_a_trade_waits_for_the_price"
  @FR-MKT-35
  Scenario: Open interest without a trade does not become a price of zero
    Given no trade has happened yet in a future
    When the broker sends its open interest alone
    Then no frame with a last price of 0 goes out
    And the open interest comes with the first traded price

  # Source: src-tauri/src/feed/registry.rs
  # Test: src-tauri/src/feed/fanout_tests.rs "each_mode_a_client_holds_gets_one_frame_per_tick"
  # Test: src-tauri/src/feed/fanout_tests.rs "a_lower_mode_packet_reaches_only_the_modes_it_fills"
  @FR-MKT-36
  Scenario: One tick, one frame for each mode held
    Given a client holds LTP and Quote of the same stock
    When a full tick arrives
    Then it receives one LTP frame and one Quote frame
    When a tick arrives that carries only the price
    Then it receives only an LTP frame

  # Source: src-tauri/src/feed/bridge/snapshot.rs
  # Test: src-tauri/src/feed/bridge.rs "a_new_broker_connection_starts_every_quote_afresh"
  # Test: src-tauri/src/feed/bridge/packet_tests.rs "a_reconnect_forgets_only_its_own_connections_quotes"
  @FR-MKT-37
  Scenario: Nothing old after the broker feed reconnects
    Given a stock's open price was known before the broker feed dropped
    When the feed is back and sends a book without a quote
    Then the frame carries the book and no open price

  # Source: src-tauri/src/websocket/manager.rs
  # Test: src-tauri/src/websocket/manager/broker_session_tests.rs "ending_a_session_forgets_its_references_in_the_same_step"
  # Test: src-tauri/src/feed/bridge/apply/tests.rs "a_take_that_lands_after_its_broker_session_ended_is_not_left_behind"
  @FR-MKT-37
  Scenario: Subscriptions of an ended broker session are not left behind
    Given a client's subscribe is still on its way when the trader logs in again
    When the client later unsubscribes
    Then the broker streams nothing for it any more

  # Source: src/lib/MarketDataManager.ts
  # Test: src/lib/MarketDataManager.epoch.test.ts "does not carry an old depth into a new session"
  # Test: src/lib/MarketDataManager.epoch.test.ts "keeps merging within one session"
  @FR-MKT-38
  Scenario: A page does not mix two sessions
    Given an option showed a bid of 100 and an ask of 101
    When the connection drops, comes back and brings only a last price of 120
    Then the page shows 120
    And the bid and ask from before the drop are gone

  # Source: src-tauri/src/websocket/manager.rs
  # Test: src-tauri/src/websocket/manager/tests.rs "resubscribes_after_reconnect_and_publishes_ticks"
  # Test: src-tauri/src/websocket/manager/tests.rs "stall_watchdog_reconnects_a_silent_socket"
  @FR-MKT-39
  Scenario Outline: The broker feed repairs itself
    Given an instrument is streaming
    When the broker's connection <problem>
    Then the feed connects again by itself
    And the instrument is subscribed again

    Examples:
      | problem                    |
      | drops                      |
      | stays silent for too long  |

  # Source: src-tauri/src/websocket/manager.rs
  # Test: src-tauri/tests/it/feed_noren_outage.rs "a_long_outage_never_stops_the_noren_feed"
  @FR-MKT-39
  Scenario: A long outage does not end the feed
    Given the broker refuses 30 connections in a row
    When the broker is back
    Then the feed connects without the trader doing anything

  # Source: src-tauri/src/websocket/manager.rs
  # Test: src-tauri/src/websocket/manager/tests.rs "handshake_refusal_stops_reconnecting"
  # Test: src-tauri/src/websocket/manager/tests.rs "auth_failed_frame_stops_the_loop"
  @FR-MKT-40
  Scenario: A login the broker no longer accepts
    When the broker refuses the feed because the login has expired
    Then the feed stops trying
    And the trader is asked to log in to the broker again

  # Source: src/lib/MarketDataManager.ts
  # Test: src/lib/MarketDataManager.test.ts "applies every quoted row and skips rows that carry an error"
  # Test: src/lib/MarketDataManager.test.ts "keeps one REST call in flight, so an older answer cannot land after a newer one"
  # Test: src/lib/MarketDataManager.test.ts "does not let an old REST fallback session replace a newer WebSocket tick"
  @FR-MKT-41
  Scenario: Pages keep their prices when the feed cannot be reached
    Given a page shows five instruments and cannot reach the feed
    When it polls the quotes instead
    Then each quoted instrument gets its price
    And one that cannot be quoted does not stop the others
    And an old answer never replaces a newer price

  # Source: src/lib/depthFallback.ts
  # Test: src/lib/MarketDataManager.depthFallback.test.ts "keeps a refused Depth at Quote once and gives Depth consumers the quote"
  @FR-MKT-42
  Scenario: A page falls back to the quote when a broker streams no depth
    Given the connected broker does not stream market depth for a stock
    When a page asks for its depth
    Then the page gets the last price, the best bid and the best ask
    And it knows that depth is not available

  # Source: src-tauri/src/feed/outbox.rs
  # Test: src-tauri/tests/it/feed_behaviour.rs "slow_consumer_memory_is_bounded_and_gets_latest"
  @FR-MKT-43
  Scenario: A slow reader gets the latest price
    Given a client that stops reading for a while
    When it reads again
    Then it receives the latest price of each instrument
    And not every price it missed

  # Source: src-tauri/src/feed/outbox.rs
  # Test: src-tauri/tests/it/feed_behaviour.rs "non_reading_client_is_disconnected_at_control_cap"
  @FR-MKT-43
  Scenario: A client that never reads is closed
    Given a client keeps sending requests and never reads the answers
    When too many answers are waiting
    Then it is disconnected

  # Source: src-tauri/src/feed/server/waiting.rs
  # Test: src-tauri/tests/it/feed_behaviour.rs "callers_who_never_authenticate_keep_no_client_out"
  # Test: src-tauri/tests/it/feed_behaviour.rs "others_cannot_fill_this_computers_connection_pool"
  @FR-MKT-44
  Scenario: Strangers who never sign in keep nobody out
    Given callers from the network fill the room for those not signed in
    When one more caller arrives
    Then the oldest waiting caller is asked to leave with code 1013
    And a client that signs in is served
    And the app's own pages can still connect

  # Source: src-tauri/src/feed/server/budget.rs
  # Test: src-tauri/tests/it/feed_budget.rs "a_message_flood_is_closed_after_its_budget"
  # Test: src-tauri/tests/it/feed_budget.rs "real_clients_stay_inside_the_default_budget"
  @FR-MKT-45
  Scenario: A flood of messages is stopped, a large real client is not
    Given a client that subscribes to 3,000 instruments one by one
    Then it stays connected
    When another client sends messages without end
    Then that client is closed with code 1008

  # Source: src-tauri/src/feed/server/mod.rs
  # Test: src-tauri/tests/it/feed_behaviour.rs "oversize_message_closes_with_1009"
  @FR-MKT-45
  Scenario: A message that is too big
    When a client sends a message over the size limit
    Then it is closed with code 1009

  # Source: src-tauri/src/feed/mod.rs
  # Test: src-tauri/tests/it/feed_app.rs "service_moves_on_port_change_and_reports_a_taken_port"
  @FR-MKT-46
  Scenario: Another program holds the feed's port
    Given another program uses the port of the feed
    When the app starts its feed
    Then the Health page shows an alert that names the taken port
    And the feed starts by itself once the port is free
