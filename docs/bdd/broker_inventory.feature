Feature: The brokers OpenAlgo knows
  One row for each broker, in the order of the catalogue. "website" sends the
  trader to the broker's own login page and back, "form" asks for the day's PIN,
  password or code on a card in the app, and "saved keys" signs in with one click.
  The names and keys are read from src-tauri/src/brokers/setup_guide.rs. The tests
  hold that every broker has an entry that fits its sign-in and its adapter; no
  test repeats each label.

  # Source: src-tauri/src/brokers/catalog.rs
  # Source: src-tauri/src/brokers/setup_guide.rs
  # Test: src-tauri/src/brokers/catalog.rs "catalogue_has_all_web_brokers"
  # Test: src-tauri/src/brokers/catalog.rs "sign_in_kind_matches_the_catalogue"
  # Test: src-tauri/src/brokers/setup_guide.rs "every_broker_has_help_consistent_with_its_sign_in"
  @FR-BRK-01 @FR-BRK-02
  Scenario Outline: <name> can be set up and signed in to
    Given a trader with an account at <name>
    When they open Broker Configuration and choose "<name>"
    Then the page asks for: <keys>
    And Login with <name> signs in by <sign-in>
    And the app has a working adapter under the id "<broker>"

    Examples:
      | broker         | name                  | sign-in    | keys                                                                                     |
      | aliceblue      | Alice Blue            | website    | App Code, API Secret, User ID                                                            |
      | angel          | Angel One             | form       | SmartAPI Key                                                                             |
      | arrow          | Arrow                 | website    | App ID, App Secret, Client ID                                                            |
      | coindcx        | CoinDCX               | saved keys | API Key, API Secret                                                                      |
      | compositedge   | CompositEdge          | website    | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | definedge      | Definedge             | form       | API Token, API Secret                                                                    |
      | deltaexchange  | Delta Exchange        | saved keys | API Key, API Secret                                                                      |
      | dhan           | Dhan                  | website    | Client ID, API Key, API Secret                                                           |
      | dhan_sandbox   | Dhan (Sandbox)        | saved keys | Client ID, Sandbox Access Token                                                          |
      | firstock       | Firstock              | form       | Vendor Code, API Key                                                                     |
      | fivepaisa      | 5 Paisa               | form       | User Key, User ID, Client Code, Encryption Key                                           |
      | fivepaisaxts   | 5 Paisa (XTS)         | saved keys | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | flattrade      | Flattrade             | website    | Client ID, API Key, API Secret                                                           |
      | fyers          | Fyers                 | website    | App ID, App Secret                                                                       |
      | groww          | Groww                 | form       | API Key, API Secret (optional)                                                           |
      | hdfcsecurities | HDFC Securities       | website    | API Key, API Secret, Client ID                                                           |
      | hdfcsky        | HDFC Sky              | website    | API Key, API Secret, Client ID                                                           |
      | ibulls         | Ibulls                | saved keys | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | iifl           | IIFL                  | saved keys | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | iiflcapital    | IIFL Capital          | website    | App Key, App Secret                                                                      |
      | indmoney       | IndMoney              | form       | Client ID, Access Token (optional)                                                       |
      | jainamxts      | JainamXts             | saved keys | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | kotak          | Kotak Securities      | form       | UCC, Access Token                                                                        |
      | motilal        | Motilal Oswal         | form       | API Key, API Secret (optional)                                                           |
      | mstock         | mStock by Mirae Asset | form       | Client Code, API Key                                                                     |
      | nubra          | Nubra                 | form       | Registered Mobile Number, MPIN                                                           |
      | nuvama         | Nuvama                | website    | API Key, API Secret, Account ID                                                          |
      | paytm          | Paytm Money           | website    | API Key, API Secret                                                                      |
      | pocketful      | Pocketful             | website    | App ID, App Secret                                                                       |
      | rmoney         | RMoney                | saved keys | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | rupeezy        | Rupeezy               | website    | Application ID, API Key, Client ID                                                       |
      | sahi           | Sahi                  | form       | API Key, API Secret                                                                      |
      | samco          | Samco                 | form       | API Key, API Secret                                                                      |
      | shoonya        | Shoonya               | website    | User ID, Client ID, Secret Key                                                           |
      | tradejini      | Tradejini             | form       | API Key                                                                                  |
      | tradesmart     | TradeSmart            | website    | User ID, App ID, Secret Key                                                              |
      | upstox         | Upstox                | website    | API Key, API Secret                                                                      |
      | wisdom         | Wisdom Capital        | saved keys | Interactive App Key, Interactive Secret Key, Market Data App Key, Market Data Secret Key |
      | zebu           | Zebu                  | website    | User ID, Client ID, Secret Key                                                           |
      | zerodha        | Zerodha               | website    | API Key, API Secret                                                                      |

  # Source: src-tauri/src/services/broker_config_service.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "lists_every_broker_with_its_sign_in_and_needs"
  @FR-BRK-02
  Scenario: The broker list comes from the app, not from a page
    Given a signed-in trader
    When a page asks for GET /api/broker/list
    Then every broker of the catalogue is in the answer once
    And each one names its kind of sign-in and the keys it needs
    And only a broker that signs in on its own website has a redirect URL

  # Source: src/lib/brokerCatalog.ts
  # Test: src/lib/brokerCatalog.test.ts "is the server catalogue, broker for broker"
  # Test: src/lib/brokerCatalog.test.ts "is the count every guide and the README give"
  @FR-BRK-01
  Scenario: The number of brokers is the same everywhere
    When a trader reads the FAQ, a guide or the README
    Then the brokers named and counted are those of the catalogue

  # Source: src-tauri/src/brokers/setup_guide.rs
  # Test: src-tauri/src/brokers/setup_guide.rs "each_joined_key_is_asked_for_one_box_per_part"
  # Test: src-tauri/src/brokers/setup_guide.rs "a_joined_key_is_checked_part_by_part"
  @FR-BRK-06
  Scenario Outline: A key made of several values has a box for each
    When the trader enters the first key of <broker>
    Then the page shows the boxes: <boxes>
    And the values are joined in that order when they are saved

    Examples:
      | broker     | boxes                          |
      | Dhan       | Client ID, API Key             |
      | 5 Paisa    | User Key, User ID, Client Code |
      | Flattrade  | Client ID, API Key             |
      | Shoonya    | User ID, Client ID             |
      | TradeSmart | User ID, App ID                |
      | Zebu       | User ID, Client ID             |
