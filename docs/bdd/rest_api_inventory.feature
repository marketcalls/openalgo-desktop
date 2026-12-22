Feature: The REST API
  Programs written for OpenAlgo web talk to the app without a change: the same
  paths, the same fields, the same errors and the same limits.

  # ------------------------------------------------------------- endpoints

  # One row for each method and path the router serves, 72 in all, in its order.
  # Source: src-tauri/src/server/api_v1/mod.rs
  # Source: src-tauri/src/server/ratelimit/api_limits.rs
  # Test: src-tauri/src/server/tests/route_inventory.rs "every_api_route_is_classified"
  # Test: src-tauri/src/server/tests/route_inventory.rs "every_api_route_refuses_a_wrong_or_missing_key"
  # Test: src-tauri/src/server/ratelimit/api_limits.rs "every_web_route_has_its_own_endpoint"
  # Test: src-tauri/src/server/ratelimit/api_limits.rs "limits_are_the_webs"
  @FR-API-01 @FR-API-16
  Scenario Outline: <method> <path> <what>
    Given the trader is signed in to OpenAlgo
    When a client sends <method> <path>
    Then the endpoint <what>
    And the client has to prove itself with <proof>
    And one caller may ask <limit>

    Examples:
      | method | path                           | what                                   | proof             | limit        |
      | POST   | /api/v1/ping                   | checks the key and the broker session  | the API key       | 100 a second |
      | POST   | /api/v1/analyzer               | says whether analyzer mode is on       | the API key       | 100 a second |
      | POST   | /api/v1/analyzer/toggle        | switches analyzer mode                 | the API key       | 100 a second |
      | POST   | /api/v1/market/holidays        | lists a year's market holidays         | the API key       | 100 a second |
      | POST   | /api/v1/market/timings         | gives a day's market hours             | the API key       | 100 a second |
      | POST   | /api/v1/funds                  | gives funds and margins                | the API key       | 100 a second |
      | POST   | /api/v1/orderbook              | lists today's orders                   | the API key       | 100 a second |
      | POST   | /api/v1/tradebook              | lists today's trades                   | the API key       | 100 a second |
      | POST   | /api/v1/positionbook           | lists open and closed positions        | the API key       | 100 a second |
      | POST   | /api/v1/holdings               | lists holdings and their totals        | the API key       | 100 a second |
      | POST   | /api/v1/orderstatus            | gives one order's status               | the API key       | 100 a second |
      | POST   | /api/v1/openposition           | gives one position's size              | the API key       | 100 a second |
      | POST   | /api/v1/pnl/symbols            | gives sandbox P&L by symbol            | the API key       | 100 a second |
      | POST   | /api/v1/charges                | works out a trade's charges            | the API key       | 100 a second |
      | POST   | /api/v1/placeorder             | places an order                        | the API key       | 10 a second  |
      | POST   | /api/v1/placesmartorder        | moves a position to a target           | the API key       | 10 a second  |
      | POST   | /api/v1/modifyorder            | changes a working order                | the API key       | 10 a second  |
      | POST   | /api/v1/cancelorder            | cancels one order                      | the API key       | 10 a second  |
      | POST   | /api/v1/cancelallorder         | cancels all working orders             | the API key       | 100 a second |
      | POST   | /api/v1/closeposition          | closes all positions                   | the API key       | 100 a second |
      | POST   | /api/v1/basketorder            | places several orders                  | the API key       | 100 a second |
      | POST   | /api/v1/splitorder             | places one order in chunks             | the API key       | 100 a second |
      | POST   | /api/v1/optionsorder           | places an option order by offset       | the API key       | 10 a second  |
      | POST   | /api/v1/optionsmultiorder      | places an option order of several legs | the API key       | 10 a second  |
      | POST   | /api/v1/placegttorder          | places a GTT                           | the API key       | 10 a second  |
      | POST   | /api/v1/modifygttorder         | changes a GTT                          | the API key       | 10 a second  |
      | POST   | /api/v1/cancelgttorder         | cancels a GTT                          | the API key       | 10 a second  |
      | POST   | /api/v1/gttorderbook           | lists GTT orders                       | the API key       | 100 a second |
      | POST   | /api/v1/quotes                 | gives one symbol's quote               | the API key       | 100 a second |
      | POST   | /api/v1/multiquotes            | gives several quotes                   | the API key       | 100 a second |
      | POST   | /api/v1/depth                  | gives the order book of a symbol       | the API key       | 100 a second |
      | POST   | /api/v1/history                | gives candles                          | the API key       | 100 a second |
      | POST   | /api/v1/intervals              | lists the broker's candle intervals    | the API key       | 100 a second |
      | GET    | /api/v1/ticker/{symbol}        | gives candles as JSON or text          | the API key       | 100 a second |
      | POST   | /api/v1/symbol                 | gives a symbol's details               | the API key       | 100 a second |
      | POST   | /api/v1/search                 | searches symbols                       | the API key       | 100 a second |
      | POST   | /api/v1/expiry                 | lists expiries                         | the API key       | 100 a second |
      | GET    | /api/v1/instruments            | gives all instruments as JSON or CSV   | the API key       | 100 a second |
      | POST   | /api/v1/margin                 | gives the margin a set of orders needs | the API key       | 100 a second |
      | POST   | /api/v1/optionsymbol           | finds an option by offset              | the API key       | 100 a second |
      | POST   | /api/v1/optionchain            | gives an option chain                  | the API key       | 100 a second |
      | POST   | /api/v1/syntheticfuture        | gives a synthetic future price         | the API key       | 100 a second |
      | POST   | /api/v1/optiongreeks           | gives one option's Greeks              | the API key       | 30 a minute  |
      | POST   | /api/v1/multioptiongreeks      | gives several options' Greeks          | the API key       | 100 a second |
      | GET    | /api/v1/chart                  | reads chart preferences                | the API key       | 100 a second |
      | POST   | /api/v1/chart                  | saves chart preferences                | the API key       | 100 a second |
      | POST   | /api/v1/strategy/list          | lists strategies                       | the API key       | 100 a second |
      | POST   | /api/v1/strategy/status        | gives a strategy's state               | the API key       | 100 a second |
      | POST   | /api/v1/strategy/start         | starts a strategy                      | the API key       | 100 a second |
      | POST   | /api/v1/strategy/stop          | stops a strategy                       | the API key       | 100 a second |
      | POST   | /api/v1/strategy/close_all     | closes a strategy's legs               | the API key       | 100 a second |
      | POST   | /api/v1/strategy/close_leg     | closes one leg                         | the API key       | 100 a second |
      | POST   | /api/v1/strategy/runs          | lists a strategy's runs                | the API key       | 100 a second |
      | POST   | /api/v1/strategy/orders        | lists a strategy's orders              | the API key       | 100 a second |
      | POST   | /api/v1/strategy/events        | lists a strategy's events              | the API key       | 100 a second |
      | POST   | /api/v1/sectorrotation         | gives the sector rotation map          | the API key       | 30 a minute  |
      | POST   | /api/v1/sectorrotation/        | gives the sector rotation map          | the API key       | 30 a minute  |
      | GET    | /api/v1/sectorrotation/options | lists the map's fixed choices          | nothing           | 30 a minute  |
      | POST   | /api/v1/telegram/notify        | sends a Telegram message               | the API key       | 30 a minute  |
      | GET    | /api/v1/telegram/config        | reads the bot's settings               | the API key       | 30 a minute  |
      | POST   | /api/v1/telegram/config        | saves the bot's settings               | the API key       | 30 a minute  |
      | POST   | /api/v1/telegram/start         | starts the bot                         | the API key       | 30 a minute  |
      | POST   | /api/v1/telegram/stop          | stops the bot                          | the API key       | 30 a minute  |
      | GET    | /api/v1/telegram/users         | lists linked chats                     | the API key       | 30 a minute  |
      | POST   | /api/v1/telegram/broadcast     | sends to all linked chats              | the API key       | 5 a minute   |
      | GET    | /api/v1/telegram/stats         | gives bot statistics                   | the API key       | 30 a minute  |
      | GET    | /api/v1/telegram/preferences   | reads a chat's alert choices           | the API key       | 30 a minute  |
      | POST   | /api/v1/telegram/preferences   | saves a chat's alert choices           | the API key       | 30 a minute  |
      | POST   | /api/v1/telegram/webhook       | takes an update from Telegram          | Telegram's secret | 100 a second |
      | POST   | /api/v1/whatsapp/notify        | sends a WhatsApp message               | the API key       | 30 a minute  |
      | POST   | /api/v1/slack/notify           | sends a Slack message                  | the API key       | 30 a minute  |
      | POST   | /api/v1/discord/notify         | sends a Discord message                | the API key       | 30 a minute  |

  # Source: src-tauri/src/server/api_v1/mod.rs
  # Test: src-tauri/tests/it/api_v1_inventory.rs "every_web_endpoint_is_served_or_named_as_not_served"
  @FR-API-19
  Scenario: Nothing of the web is missing without a reason
    When each endpoint OpenAlgo web registers is asked for
    Then it is served
    But the portfolio and SIP backtester endpoints are not, and the reason is written down

  # Source: src-tauri/src/server/envelope.rs
  # Test: src-tauri/src/server/tests.rs "error_fixtures_match_the_web"
  @FR-API-02
  Scenario Outline: A wrong address
    When a client sends <request>
    Then the answer is <answer>

    Examples:
      | request                   | answer                          |
      | POST /api/v1/doesnotexist | 404 "Not found" with the path   |
      | GET /api/v1/funds         | 404 "Not found" with the path   |
      | POST /api/v1/ping/        | the same as for /api/v1/ping    |

  # -------------------------------------------------------------- the key

  # Source: src-tauri/src/server/api_v1/mod.rs
  # Test: src-tauri/src/server/tests.rs "ping_fixtures_match_the_web"
  @FR-API-03
  Scenario: The key only in a header is a missing key
    When a client calls /api/v1/ping with the key in the X-API-KEY header alone
    Then the answer is 400 with "Missing data for required field." for apikey

  # Source: src-tauri/src/server/api_v1/notify.rs
  # Test: src-tauri/tests/it/api_v1_telegram.rs "the_key_comes_from_the_web_places_and_a_bad_one_is_401"
  @FR-API-03 @FR-API-04
  Scenario: The messaging endpoints read the header too
    When a client sends a Telegram request with the key in the X-API-KEY header
    Then the key is accepted
    And a wrong key there is answered with 401 "Invalid or missing API key"

  # Source: src-tauri/src/server/api_v1/mod.rs
  # Test: src-tauri/src/server/tests/route_inventory.rs "every_api_route_refuses_a_wrong_or_missing_key"
  @FR-API-04
  Scenario: A wrong key opens nothing
    Given a request that is right in every way but its key
    When it is sent to each endpoint that takes a key
    Then none of them succeeds
    And orders, books and prices answer 403 "Invalid openalgo apikey"

  # Source: src-tauri/src/server/api_v1/mod.rs
  # Test: src-tauri/src/server/tests.rs "valid_key_without_broker_session_is_invalid_like_the_web"
  @FR-API-05
  Scenario: A right key without a broker
    Given no broker is logged in
    When a client with a right key calls /api/v1/ping
    Then the answer is 403 "Invalid openalgo apikey", as on the web

  # Source: src-tauri/src/server/api_v1/data.rs
  # Test: src-tauri/src/server/tests/api_parity.rs "history_from_historify_needs_no_broker_session"
  # Test: src-tauri/tests/it/webui2.rs "api_v1_charges_needs_no_broker_session"
  @FR-API-05
  Scenario: What works without a broker
    Given no broker is logged in
    When a client asks for stored history, or for the charges of a trade
    Then it gets its answer

  # Source: src-tauri/src/server/api_v1/sector_rotation.rs
  # Test: src-tauri/src/server/tests/route_inventory.rs "the_api_routes_without_a_key_hold_nothing_of_the_account"
  @FR-API-06
  Scenario: The endpoints without a key
    When a stranger calls /api/v1/sectorrotation/options
    Then the answer is the map's fixed lists and nothing of the account
    And an update sent to /api/v1/telegram/webhook changes nothing

  # Source: src-tauri/src/services/apikey_service.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "locked_before_sign_in_and_after_logout_every_surface_refuses"
  @FR-API-07
  Scenario: The API is off until the trader signs in
    Given OpenAlgo has started and nobody has signed in
    When a client calls the API with a right key
    Then the answer is 503 and says to sign in to OpenAlgo
    And it is the same after the trader logs out

  # ------------------------------------------------- requests and answers

  # Source: src-tauri/src/services/schema.rs
  # Test: src-tauri/src/server/tests.rs "ping_fixtures_match_the_web"
  # Test: src-tauri/src/server/envelope.rs "apikey_only_rules"
  @FR-API-08
  Scenario: A field the endpoint does not know
    When a client sends a field that /api/v1/ping does not know
    Then the answer is 400 with "Unknown field." for that field

  # Source: src-tauri/src/server/api_v1/mod.rs
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-API-09
  Scenario Outline: Three forms of a field error
    When a client sends <request>
    Then the answer is 400
    And its message is <message>

    Examples:
      | request                                | message                                        |
      | a quote request without a symbol       | an object that names the field                 |
      | an order for a quantity of 0           | one line of text that names the field          |
      | an options multi-order without legs    | "Validation error", with the fields in errors  |

  # Source: src-tauri/src/server/envelope.rs
  # Test: src-tauri/src/server/tests.rs "error_fixtures_match_the_web"
  # Test: src-tauri/src/server/tests.rs "oversized_bodies_are_refused_with_json"
  @FR-API-10
  Scenario Outline: A body that cannot be read
    When a client sends <body>
    Then the answer has the status <status>

    Examples:
      | body                         | status |
      | JSON that is cut off         | 400    |
      | no body at all               | 400    |
      | a JSON list                  | 500    |
      | a body that is not JSON      | 500    |
      | more than 1 MiB              | 413    |

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/tests/it/api_v1_gtt_body_shape.rs "a_body_that_is_not_an_object_is_refused_with_400"
  @FR-API-10
  Scenario: A JSON list sent to change a GTT
    When a client sends a JSON list to modify or cancel a GTT
    Then the answer is 400 "Send the request as a JSON object."

  # Source: src-tauri/src/server/envelope.rs
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-API-11 @FR-API-12 @FR-API-15 @FR-API-18
  Scenario: Every recorded answer of the web is given again
    Given the requests and answers recorded from OpenAlgo web in analyzer mode
    When each request is sent to the app
    Then the status, the keys and the values are those of the recording
    And a difference is accepted only where it is listed with its reason

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/src/server/tests.rs "live_funds_go_through_the_broker_with_web_string_values"
  # Test: src-tauri/src/services/account_service.rs "live_funds_are_two_decimal_strings"
  @FR-API-13
  Scenario: Live funds are text, as on the web
    Given the broker reports 125000.5 of available cash
    When a client asks for its funds in Live mode
    Then availablecash is the text "125000.50"

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/tests/it/broker_coindcx.rs "sizes_below_one_coin_reach_the_api"
  # Test: src-tauri/tests/it/webui2.rs "order_status_and_book_carry_a_fractional_crypto_size"
  @FR-API-14
  Scenario: A size below one coin is not zero
    Given 0.33 BTC is offered on a crypto exchange
    When a client asks for the depth
    Then the quantity is 0.33
    And the order book and the order status give a fractional order size as it is

  # -------------------------------------------------------- rate limits

  # Source: src-tauri/src/server/ratelimit/api_limits.rs
  # Test: src-tauri/src/server/tests.rs "api_rate_limit_is_100_per_second_per_ip_with_flask_body"
  # Test: src-tauri/src/server/tests.rs "order_bucket_429_matches_fixture"
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-API-17
  Scenario Outline: One request too many
    Given a client has used up the limit of <endpoint>
    When it sends one more request in the same window
    Then the answer is 429 with the message "<message>"
    And there are no rate-limit headers

    Examples:
      | endpoint           | message          |
      | /api/v1/ping       | 100 per 1 second |
      | /api/v1/placeorder | 10 per 1 second  |

  # Source: src-tauri/src/server/ratelimit/api_limits.rs
  # Test: src-tauri/src/server/tests/api_limits.rs "order_endpoints_count_in_their_own_windows"
  # Test: src-tauri/src/server/tests/api_limits.rs "slack_and_discord_notify_each_allow_30_a_minute"
  @FR-API-16
  Scenario: Placing does not use up cancelling
    When a client places 10 orders and cancels 10 orders within one second
    Then no request is refused for the limit
    But the 11th order of that second is

  # Source: src-tauri/src/services/analyzer_service.rs
  # Test: src-tauri/src/server/tests/api_parity.rs "the_analyzer_toggle_is_refused_in_semi_auto"
  # Test: src-tauri/src/server/tests/api_parity.rs "the_analyzer_toggle_is_refused_when_the_order_mode_cannot_be_read"
  @FR-API-20
  Scenario: A client cannot switch the mode past the trader
    Given the account is in Semi-Auto mode
    When a client asks to switch analyzer mode
    Then it is refused and the mode stays as it was
    And the same happens when the order mode cannot be read
