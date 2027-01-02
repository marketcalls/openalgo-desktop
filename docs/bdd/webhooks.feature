Feature: Webhooks and the tunnel
  A signal from TradingView, GoCharting, Chartink or the trader's own program
  becomes an order. Only the right credential gets in, and what cannot be
  acted on is refused with a reason.

  # Source: src-tauri/src/services/order_service/smart.rs
  # Test: src-tauri/src/services/order_service/smart.rs "smart_order_decision_table"
  @FR-HOOK-01
  Scenario Outline: A TradingView strategy alert brings the position to a size
    Given the trader holds <held> SBIN
    When an alert arrives with position_size <wanted>
    Then <order> is sent

    Examples:
      | held | wanted | order            |
      | 0    | 10     | a buy order of 10 |
      | 10   | 0      | a sell order of 10 |
      | 10   | 10     | no order         |

  # Source: src-tauri/src/server/routes/
  # Test: src-tauri/tests/it/webui2.rs "semi_auto_queues_then_approve_executes_once"
  @FR-HOOK-01
  Scenario: An alert in Semi-Auto waits for the trader
    Given the order mode is Semi-Auto
    When an order arrives at /api/v1 with the trader's API key
    Then it waits in the Action Center
    And it is sent once when the trader approves it

  # Source: src/pages/TradingView.tsx
  # Source: src/pages/GoCharting.tsx
  # Test: none
  @FR-HOOK-02 @no-automated-test
  Scenario Outline: The page writes the alert for the trader
    Given the trader opens the <page> page and picks a symbol
    Then they can copy the address and the message for their alert
    And the page warns them when the address works on this computer only

    Examples:
      | page        |
      | TradingView |
      | GoCharting  |

  # Source: src-tauri/src/chartink/webhook.rs
  # Test: src-tauri/tests/it/chartink.rs "a_valid_buy_alert_places_exactly_one_order"
  @FR-HOOK-03 @FR-HOOK-06
  Scenario: A Chartink alert trades the mapped symbols
    Given a Chartink strategy with SBIN mapped to a quantity of 10
    When an alert named "Breakout BUY scan" arrives for SBIN and another symbol
    Then one buy order for 10 SBIN is sent
    And nothing is sent for the other symbol

  # Source: src-tauri/src/chartink/webhook.rs
  # Test: src-tauri/tests/it/chartink.rs "the_keyword_is_read_from_the_alert_name_then_the_scan_name"
  # Test: src-tauri/tests/it/chartink.rs "alerts_are_refused_like_the_web"
  @FR-HOOK-05
  Scenario Outline: The keyword of a Chartink alert
    Given a Chartink strategy with SBIN mapped to a quantity of 10
    When an alert named "<alert name>" arrives from the scan "<scan name>"
    Then <result>

    Examples:
      | alert name          | scan name    | result                  |
      | BUY - RSI Oversold  | RSI oversold | 10 SBIN are bought      |
      | SHORT entry         | BUY breakout | 10 SBIN are sold        |
      | no keyword          | no keyword   | it is refused with 400  |

  # Source: src-tauri/src/chartink/webhook.rs
  # Test: src-tauri/tests/it/chartink.rs "short_enters_with_a_sell_and_sell_and_cover_exit_with_smart_orders"
  @FR-HOOK-07
  Scenario Outline: An exit closes what is held
    Given a Chartink strategy with SBIN mapped to a quantity of 10
    And the trader holds <held> SBIN
    When an alert with the keyword <keyword> arrives
    Then <order>

    Examples:
      | held     | keyword | order              |
      | 25       | SELL    | 25 SBIN are sold   |
      | short 10 | COVER   | 10 SBIN are bought |

  # Source: src-tauri/src/chartink/webhook.rs
  # Test: src-tauri/tests/it/chartink.rs "alerts_are_refused_like_the_web"
  @FR-HOOK-08
  Scenario Outline: The times of an intraday Chartink strategy
    Given an intraday Chartink strategy and an alert at 09:42 IST
    When its times are <times> and the keyword is <keyword>
    Then the alert is <result>

    Examples:
      | times          | keyword | result  |
      | 10:00 to 15:00 | BUY     | refused |
      | 09:15 to 09:30 | BUY     | refused |
      | 09:15 to 09:30 | COVER   | taken   |

  # Source: src-tauri/src/chartink/mod.rs
  # Test: src-tauri/tests/it/chartink.rs "intraday_strategies_are_squared_off_once_per_day"
  # Test: src-tauri/tests/it/chartink.rs "a_square_off_passed_over_in_sleep_runs_late_in_its_own_session"
  @FR-HOOK-09
  Scenario Outline: The square-off of an intraday Chartink strategy
    Given an intraday Chartink strategy with a square-off time of 09:40 IST
    And an open position in its symbol
    When the app looks at the clock <when>
    Then the position is <result>

    Examples:
      | when                                        | result       |
      | at 09:42 IST                                | closed once  |
      | at 10:32 IST, after the computer was asleep | closed once  |
      | at 09:30 IST on the next day                | not touched  |

  # Source: src-tauri/src/services/core.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "locked_before_sign_in_and_after_logout_every_surface_refuses"
  # Test: src-tauri/src/server/tests/flow_triggers/settings.rs "a_locked_app_refuses_a_known_token_and_does_not_know_an_unknown_one"
  @FR-HOOK-10
  Scenario Outline: Alerts while nobody is signed in
    Given the trader has <state>
    When a correct <kind> alert arrives
    Then the answer has status 503 and nothing is traded
    And the answer says to sign in to OpenAlgo

    Examples:
      | state                                | kind     |
      | started the app and not signed in yet | strategy |
      | signed out                           | Chartink |
      | signed out                           | Flow     |

  # Source: src-tauri/src/server/ratelimit.rs
  # Test: src-tauri/tests/it/strategy/webhook_security.rs "a_burst_over_the_limit_is_refused_before_any_check_or_order"
  # Test: src-tauri/tests/it/chartink.rs "unknown_ids_answer_404_and_a_burst_is_refused_before_lookup"
  # Test: src-tauri/src/server/tests/flow_triggers.rs "webhooks_are_rate_limited_per_caller_and_per_token"
  @FR-HOOK-11
  Scenario: More than 100 alerts in a minute
    Given a caller that sent 100 alerts within a minute
    When it sends one more, even a correct one
    Then the answer has status 429
    And no order is sent for it

  # Source: src-tauri/src/chartink/webhook.rs
  # Test: src-tauri/tests/it/chartink.rs "wrong_ids_from_rotating_addresses_lock_the_webhook_until_unlocked"
  @FR-HOOK-12
  Scenario: Guessing a Chartink address locks it
    Given ten callers tried wrong versions of one Chartink address
    When a correct alert arrives
    Then it is refused and the answer says how to unlock the webhook
    When the trader turns the strategy off and on again
    Then a correct alert is traded

  # Source: src-tauri/src/strategy/webhook.rs
  # Test: src-tauri/tests/it/strategy/webhook_security.rs "rotating_source_addresses_still_trips_the_per_webhook_lockout"
  @FR-HOOK-04 @FR-HOOK-12
  Scenario: Changing addresses does not help a caller outside the allowlist
    Given a strategy webhook with an allowlist of addresses
    And alerts with its token, each from another address outside that list
    When the tenth has arrived within 10 minutes
    Then the webhook is locked until the trader unlocks it

  # Source: src-tauri/src/server/ratelimit.rs
  # Test: src-tauri/tests/it/strategy/webhook_security.rs "guessing_tokens_from_one_address_spends_only_its_failure_budget"
  # Test: src-tauri/src/server/tests/security.rs "s03_bad_webhook_calls_through_a_tunnel_do_not_block_a_good_one"
  # Test: src-tauri/src/server/tests/security.rs "s03_bad_keys_through_a_tunnel_do_not_block_a_valid_key"
  @FR-HOOK-13
  Scenario Outline: A stranger's guesses do not stop the trader's alerts
    Given a stranger sent many wrong <credentials> through the tunnel
    When the trader's own alert arrives through the same tunnel
    Then it is not refused because of the stranger

    Examples:
      | credentials     |
      | webhook tokens  |
      | API keys        |

  # Source: src-tauri/src/chartink/webhook.rs
  # Test: src-tauri/tests/it/chartink.rs "an_oversized_body_is_refused_unread"
  @FR-HOOK-14
  Scenario: A huge alert is not read
    When a Chartink alert of 20,000 bytes arrives
    Then the answer has status 413 and nothing is traded

  # Source: src-tauri/src/server/envelope.rs
  # Test: src-tauri/src/server/tests/security.rs "s06_webhook_secrets_never_reach_the_traffic_log"
  @FR-HOOK-15
  Scenario: A webhook address is not in the logs
    When a strategy alert and a Chartink alert arrive
    Then the traffic log shows both calls with "<redacted>" in place of the token
    And the list of unknown pages has neither token

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/tests/security.rs "s03_spoofed_forwarded_address_does_not_pass_the_webhook_allowlist"
  @FR-HOOK-16
  Scenario: A claimed address does not pass the allowlist
    Given a strategy webhook that takes alerts from 203.0.113.7 only
    When an alert comes through a tunnel with a header that claims 203.0.113.7
    Then it is refused because of its address
    And an alert from a device that has the address 203.0.113.7 passes the list

  # Source: src-tauri/src/services/tunnel/mod.rs
  # Test: src-tauri/src/server/tests/tunnel.rs "the_tunnel_opens_at_sign_in_and_closes_at_sign_out"
  # Test: src-tauri/src/server/tests/tunnel.rs "switched_off_it_stays_closed_at_sign_in_and_closes_when_turned_off"
  @FR-HOOK-17 @desktop
  Scenario: The tunnel follows the trader's session
    Given a trader who saved an ngrok authtoken and a domain and switched the tunnel on
    When they sign out
    Then the tunnel closes
    When they sign in again
    Then it opens on the same domain

  # Source: src-tauri/src/services/tunnel/supervisor.rs
  # Test: src-tauri/src/server/tests/tunnel.rs "with_the_switch_on_every_address_is_the_domain_online_or_offline"
  @FR-HOOK-18 @desktop
  Scenario: The address stays the same while the tunnel is down
    Given a saved domain and a tunnel that cannot reach ngrok
    When the trader copies a webhook address or the broker's redirect URL
    Then it has the saved domain
    And it is the same once the tunnel is online

  # Source: src-tauri/src/services/tunnel/supervisor.rs
  # Test: src-tauri/src/server/tests/tunnel.rs "without_a_domain_there_is_no_tunnel"
  # Test: src-tauri/src/services/tunnel/tests.rs "a_tunnel_on_another_address_than_the_domain_is_never_served"
  @FR-HOOK-18 @desktop
  Scenario Outline: The tunnel opens on the saved domain or not at all
    Given the tunnel is switched on and <problem>
    Then the tunnel is not open
    And the trader is told what to do about the domain

    Examples:
      | problem                                      |
      | no domain is saved                           |
      | ngrok offers another address than the domain |

  # Source: src-tauri/src/server/tunnel.rs
  # Test: src-tauri/src/server/tunnel/tests.rs "only_the_public_routes_are_reachable_by_their_exact_shape"
  # Test: src-tauri/src/server/tunnel/tests.rs "the_app_its_sign_in_and_session_routes_stay_on_this_computer"
  @FR-HOOK-19 @desktop
  Scenario Outline: What can be reached through the tunnel
    Given the tunnel is online
    When somebody opens <address> through it
    Then it is <result>

    Examples:
      | address                  | result                    |
      | /api/v1/placeorder       | passed to the app         |
      | /strategy/webhook/<token> | passed to the app        |
      | /chartink/webhook/<id>   | passed to the app         |
      | /flow/webhook/<token>    | passed to the app         |
      | /agent/webhook/<token>   | passed to the app         |
      | /agent/automations       | answered "not found"      |
      | /mcp                     | passed to the app         |
      | /dashboard               | answered "not found"      |
      | /auth/login              | answered "not found"      |
      | /api/tunnel              | answered "not found"      |

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/tunnel/tests.rs "a_tunnel_caller_is_never_this_computer_whatever_its_headers_say"
  @FR-HOOK-20 @desktop
  Scenario: A caller cannot pretend to be a local program
    Given the tunnel is online
    When a caller through it claims to be 127.0.0.1
    Then it is still treated as a caller from outside

  # Source: src-tauri/src/services/tunnel/supervisor.rs
  # Test: src-tauri/src/services/tunnel/tests.rs "a_lost_tunnel_says_so_and_opens_again_with_the_same_settings"
  @FR-HOOK-21 @desktop
  Scenario: The connection to ngrok drops
    Given the tunnel is online
    When the connection is lost
    Then the trader sees that it was lost and that it is connecting
    And it comes back on the same domain by itself

  # Source: src-tauri/src/services/tunnel/supervisor.rs
  # Test: src-tauri/src/services/tunnel/tests.rs "a_refused_authtoken_or_domain_is_not_tried_again"
  @FR-HOOK-21 @desktop
  Scenario Outline: ngrok refuses the settings
    When ngrok refuses <what>
    Then the trader is told so in words
    And the app does not try again until the settings change

    Examples:
      | what                                 |
      | the authtoken                        |
      | a domain the account does not own    |

  # Source: src-tauri/src/services/tunnel/settings.rs
  # Test: src-tauri/src/server/tests/tunnel.rs "the_authtoken_is_never_sent_back_or_logged"
  @FR-HOOK-22 @desktop
  Scenario: The ngrok authtoken stays inside
    Given the trader saved their ngrok authtoken
    When they open the tunnel's settings again
    Then the page says that one is saved and does not show it
    And the database holds it encrypted
    And no log contains it

  # Source: src-tauri/src/server/tunnel/serve.rs
  # Test: src-tauri/src/server/tunnel/tests.rs "a_slow_answer_is_told_to_the_caller_and_the_work_runs_to_its_end"
  # Test: src-tauri/src/server/tunnel/tests.rs "a_slow_body_is_cut_off_at_its_limit_and_frees_its_place"
  # Test: src-tauri/src/services/tunnel/tests.rs "a_caller_past_the_cap_is_turned_away_at_once"
  @FR-HOOK-23 @desktop
  Scenario Outline: Slow callers do not block the tunnel
    Given the tunnel is online
    When <situation>
    Then <result>

    Examples:
      | situation                                | result                                                          |
      | a caller sends its message very slowly   | its connection is closed at the time limit                      |
      | an order takes longer than the limit     | the caller is told it is still being worked on, and it finishes |
      | every place is taken and one more calls  | the new caller is turned away at once                           |

  # Source: src-tauri/src/server/tunnel.rs
  # Test: src-tauri/src/server/tunnel/tests.rs "a_broker_redirect_is_sent_on_to_this_computer"
  @FR-HOOK-24 @desktop
  Scenario: The broker's sign-in comes back through the tunnel
    Given the redirect URL at the broker has the tunnel's domain
    When the broker sends the trader's browser back to it
    Then the browser is sent on to the app on this computer
    And the broker's answer is kept complete

  # Source: src-tauri/src/server/routes/settings.rs
  # Test: src-tauri/src/server/tests/proxy.rs "the_server_build_refuses_what_only_the_desktop_offers"
  @FR-HOOK-25 @server
  Scenario Outline: The address of a server is the installer's
    Given a server installed for the trader's domain
    When the trader <change>
    Then it is refused with the reason

    Examples:
      | change                          |
      | switches the ngrok tunnel on    |
      | saves another Host Server URL   |
      | saves another WebSocket address |

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/source/tests.rs "the_trusted_proxy_names_the_visitor"
  # Test: src-tauri/src/server/source/tests.rs "a_request_without_the_proxys_secret_names_nobody"
  # Test: src-tauri/src/server/tests/proxy.rs "api_key_failures_are_counted_per_proxied_visitor"
  @FR-HOOK-26 @server
  Scenario Outline: Who a caller on a server is
    Given a server behind its web server
    When a request names the visitor 203.0.113.7 and <proof>
    Then it is counted as <caller>

    Examples:
      | proof                               | caller                   |
      | carries the web server's secret     | 203.0.113.7              |
      | carries no secret or a wrong one    | a caller without address |
