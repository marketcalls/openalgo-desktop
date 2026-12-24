Feature: AI programs over MCP
  An AI program such as Claude Desktop uses the app's tools with a token of
  its own. The trader decides whether it may trade, and from where.

  # Source: src-tauri/src/mcp/catalog/mod.rs
  # Test: src-tauri/tests/it/mcp_contract.rs "every_web_tool_is_registered_with_the_same_descriptor"
  @FR-AI-33
  Scenario: The tools of OpenAlgo web
    Given an AI program that was set up for OpenAlgo web
    When it connects to the app
    Then it finds the same 51 tools, with the same names, descriptions and inputs

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/tests/it/mcp_http.rs "missing_or_revoked_tokens_get_the_bearer_challenge"
  @FR-AI-34
  Scenario Outline: Calling with and without a token
    When an AI program calls MCP with <token>
    Then it gets <answer>

    Examples:
      | token             | answer               |
      | an active token   | an answer            |
      | no token          | a refusal, status 401 |
      | an invented token | a refusal, status 401 |
      | a revoked token   | a refusal, status 401 |

  # Source: src-tauri/src/mcp/store.rs
  # Test: src-tauri/src/mcp/store.rs "tokens_are_stored_hashed_and_revocable"
  # Test: src-tauri/tests/it/mcp_security.rs "revoking_a_token_ends_its_open_event_stream"
  @FR-AI-34
  Scenario: A token is taken away while the program is connected
    Given an AI program with an open event stream
    When the trader revokes its token
    Then the stream ends and the token no longer works
    And the database never held the token itself, only its digest

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/tests/it/mcp_http.rs "read_token_cannot_call_write_tools_and_is_audited"
  # Test: src-tauri/tests/it/mcp_contract.rs "tools_list_over_http_is_the_fixture_filtered_by_scope"
  @FR-AI-35
  Scenario Outline: A read-only token
    Given an AI program with a read-only token
    Then "<tool>" is not in its list of tools
    And calling it is refused and nothing is changed

    Examples:
      | tool                |
      | place_order         |
      | modify_order        |
      | cancel_all_orders   |
      | close_all_positions |
      | analyzer_toggle     |

  # Source: src-tauri/src/mcp/dispatch.rs
  # Test: src-tauri/tests/it/mcp_http.rs "order_tools_follow_analyzer_mode_like_the_api"
  @FR-AI-36
  Scenario Outline: Where an MCP order goes
    Given the app is in <mode>
    When an AI program on this computer with a trading token places an order
    Then the order goes to <place>

    Examples:
      | mode          | place       |
      | live mode     | the broker  |
      | analyzer mode | the sandbox |

  # Source: src-tauri/src/mcp/dispatch.rs
  # Test: src-tauri/tests/it/mcp_http.rs "an_order_in_semi_auto_waits_for_the_traders_approval"
  @FR-AI-36
  Scenario: An MCP order in Semi-Auto
    Given the trader has chosen Semi-Auto
    When an AI program with a trading token places an order
    Then the order waits in the Action Center
    And nothing reaches the broker before the trader approves it

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/tests/it/mcp_http.rs "remote_access_needs_remote_mcp_on"
  # Test: src-tauri/src/server/tests/security.rs "s03_remote_mcp_switch_applies_to_tunnel_callers"
  @FR-AI-37 @desktop
  Scenario Outline: Who can reach MCP on the desktop
    Given Remote MCP is <switch>
    When a program <where> calls MCP with an active token
    Then it <result>

    Examples:
      | switch | where                       | result            |
      | off    | on this computer            | gets an answer    |
      | off    | on another computer         | finds no such page |
      | off    | that comes through a tunnel | finds no such page |
      | on     | on another computer         | gets an answer    |

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/src/server/tests/proxy.rs "mcp_behind_the_proxy_is_not_local"
  @FR-AI-37 @server
  Scenario: On a server every caller is a remote one
    Given Remote MCP is off on a server
    When a visitor who claims to come from 127.0.0.1 calls MCP
    Then they find no such page

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/src/server/tests/security.rs "s02_tunnel_failures_never_refuse_a_valid_mcp_token"
  @FR-AI-34
  Scenario: Somebody guesses tokens through the tunnel
    Given Remote MCP is on
    When 1,000 invented tokens come in through a tunnel
    Then they are refused, after ten without being looked at further
    And the trader's own program with a good token still gets its answer

  # Source: src-tauri/src/mcp/store.rs
  # Test: src-tauri/tests/it/mcp_http.rs "remote_order_placement_is_off_until_the_trader_turns_it_on"
  # Test: src/pages/admin/RemoteMcp.test.tsx "shows order placement through Remote MCP off and saves it when turned on"
  @FR-AI-38
  Scenario: Remote MCP is on and orders are not
    Given the trader has just switched on Remote MCP
    When a program on another computer with a trading token lists the tools
    Then it finds "get_funds" and not "place_order"
    And an order it sends anyway is refused and nothing is sent
    And the refusal says where the trader can allow it

  # Source: src-tauri/src/mcp/store.rs
  # Test: src-tauri/src/mcp/store.rs "remote_orders_start_off_unless_remote_mcp_was_trading"
  @FR-AI-38 @desktop
  Scenario Outline: The switch for remote orders after an update
    Given an installation from before the switch existed
    And Remote MCP was <remote> and orders by AI programs were <orders>
    When the app is updated
    Then orders through Remote MCP are <result>

    Examples:
      | remote | orders      | result |
      | off    | allowed     | off    |
      | on     | allowed     | on     |
      | on     | not allowed | off    |

  # Source: src-tauri/src/mcp/admin.rs
  # Test: src-tauri/tests/it/mcp_http.rs "kill_switch_revokes_tokens_and_refuses_writes"
  @FR-AI-39
  Scenario: The MCP kill switch
    Given an AI program with a trading token
    When the trader uses the kill switch on the Remote MCP page and confirms it
    Then the program's token no longer works
    And a new token can read but not trade, until the trader allows orders again

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/tests/it/mcp_http.rs "per_token_rate_limits"
  @FR-AI-40
  Scenario: Too many orders in a minute
    Given an AI program with a trading token that used five order tools in a minute
    When it uses a sixth
    Then it is refused with the limit of 5 a minute
    And it can still read
    And a program with another token is not affected

  # Source: src-tauri/src/mcp/research/limits.rs
  # Test: src-tauri/tests/it/mcp_security.rs "oversized_research_requests_are_refused_before_any_fetch"
  # Test: src-tauri/tests/it/mcp_caps.rs "range_times_interval_is_capped_before_expansion"
  @FR-AI-40
  Scenario Outline: An analysis that asks for too much
    When an AI program asks for <request>
    Then it is refused with the limit
    And no data is fetched from the broker

    Examples:
      | request                                      |
      | a screen of 26 symbols                       |
      | an analysis over 9 timeframes                |
      | 5,001 bars of SBIN                           |
      | one-minute bars of SBIN over 3,000 days      |

  # Source: src-tauri/src/mcp/store.rs
  # Test: src-tauri/tests/it/mcp_http.rs "read_token_cannot_call_write_tools_and_is_audited"
  # Test: src-tauri/src/mcp/store.rs "audit_is_bounded_and_filtered"
  @FR-AI-41
  Scenario: The record of MCP calls
    Given an AI program tried to place an order with a read-only token
    When the trader opens the record on the Remote MCP page
    Then it shows the token, the tool and that it was refused
    And a digest in place of what the program sent

  # Source: src-tauri/src/mcp/stdio.rs
  # Test: src-tauri/tests/it/mcp_subcommand.rs "the_mcp_process_serves_stdio_with_no_listener_and_no_data_dir"
  # Test: src-tauri/tests/it/mcp_transport.rs "stdio_bridge_speaks_mcp_to_the_running_app"
  @FR-AI-42
  Scenario: An AI program starts the local bridge
    Given the app is running and signed in
    When Claude Desktop starts the bridge with a token in its environment
    Then it finds the app's tools
    And the bridge opens no port and writes nothing to the data folder
    And the token is not in the bridge's output

  # Source: src-tauri/src/mcp/stdio.rs
  # Test: src-tauri/tests/it/mcp_subcommand.rs "without_a_token_it_refuses_with_the_message_and_touches_nothing"
  # Test: src-tauri/tests/it/mcp_subcommand.rs "a_token_on_the_command_line_is_refused_and_never_echoed"
  # Test: src-tauri/src/mcp/stdio.rs "plain_http_only_to_this_computer"
  @FR-AI-42
  Scenario Outline: The bridge refuses to start
    When the bridge is started <how>
    Then it stops with a message and sends the token nowhere

    Examples:
      | how                                                  |
      | without a token in the environment                   |
      | with the token on the command line                   |
      | with http://192.168.1.5:5000 as the app's address    |

  # Source: src-tauri/src/mcp/stdio.rs
  # Test: src-tauri/tests/it/mcp_transport.rs "stdio_bridge_reports_a_closed_app_and_a_bad_token"
  @FR-AI-42
  Scenario: The app is closed
    Given the app is not running
    When the AI program asks for the funds through the bridge
    Then it is told that the app is not running and how to go on

  # Source: src-tauri/src/mcp/envelope.rs
  # Test: src-tauri/tests/it/mcp_http.rs "a_lost_broker_answer_is_never_reported_as_safe_to_retry"
  # Test: src-tauri/tests/it/mcp_transport.rs "stdio_bridge_never_calls_a_sent_request_unsent"
  @FR-AI-43
  Scenario Outline: An order without a clear answer
    Given an AI program placed an order
    When <problem>
    Then the program is told that the order may have been placed
    And to check the order book before it tries again

    Examples:
      | problem                                                   |
      | the broker's answer is lost                               |
      | the connection between the bridge and the app breaks off  |

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "locked_before_sign_in_and_after_logout_every_surface_refuses"
  @FR-AI-44
  Scenario Outline: Nobody is signed in
    Given an AI program with an active token
    When it calls MCP <when>
    Then it is told that the app is locked and that the trader has to sign in

    Examples:
      | when                                                  |
      | after a start of the app, before the trader signs in  |
      | after the trader has signed out                       |

  # Source: src-tauri/src/mcp/http.rs
  # Test: src-tauri/tests/it/mcp_security.rs "foreign_origins_are_refused"
  @FR-AI-45
  Scenario: A page of another website calls MCP
    Given a page of another website has got hold of an active token
    When it calls MCP from the trader's browser
    Then it is refused with status 403
