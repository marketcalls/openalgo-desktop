Feature: Who may reach OpenAlgo
  API clients, browsers, devices and the internet each get exactly the access
  the trader gave them, and an attack on one never locks out another.

  # Source: src-tauri/src/services/apikey_service.rs
  # Test: src-tauri/src/server/tests.rs "apikey_page_and_regeneration"
  @FR-SEC-23
  Scenario: A new API key stops the old one at once
    Given an API client that uses the trader's key
    When the trader makes a new key on the API Key page
    Then the old key is refused at once
    And the new key works

  # Source: src-tauri/src/server/routes/webui.rs
  # Test: src-tauri/src/server/tests/evals_security.rs "key_bearing_answers_are_not_kept_by_the_browser"
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "sec06_key_bearing_answers_are_never_cached"
  @FR-SEC-23
  Scenario: The browser keeps no copy of a key
    Given a signed-in trader
    When a page loads the API key or a new AI client token
    Then the answer tells the browser not to store it

  # Source: src-tauri/src/server/ratelimit.rs
  # Test: src-tauri/src/server/tests.rs "bad_api_keys_are_throttled_per_ip"
  # Test: src-tauri/src/server/tests/security.rs "s02_bad_mcp_tokens_share_the_failure_budget_of_bad_keys"
  @FR-SEC-24
  Scenario: Guessing keys and tokens is slowed down
    Given a caller that sent 10 wrong API keys and AI client tokens in a minute
    When it sends another wrong token
    Then it is told to slow down
    And its right token is still served

  # Source: src-tauri/src/server/middleware.rs
  # Test: src-tauri/src/server/tests/security.rs "s02_bad_keys_never_refuse_a_valid_key"
  # Test: src-tauri/src/server/tests/security.rs "s03_bad_keys_through_a_tunnel_do_not_block_a_valid_key"
  @FR-SEC-24
  Scenario: Somebody else's wrong keys never stop the right one
    Given wrong keys sent through the tunnel until the budget is spent
    When the trader's own program sends the right key the same way
    Then it is served

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/tests/security.rs "s03_no_forwarding_header_is_read_as_an_address"
  # Test: src-tauri/src/server/tests/security.rs "s03_header_variants_and_foreign_hosts_are_tunnel_requests"
  @FR-SEC-25 @desktop
  Scenario: A request cannot say where it comes from
    Given the desktop app
    When a request names an address in a forwarding header
    Then that address is not believed
    And the request is treated as one from a tunnel, not from this computer

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/tests/security.rs "s03_this_computers_lan_address_is_a_network_device"
  @FR-SEC-25 @desktop
  Scenario: This computer's network address counts as the network
    Given access from other devices is on
    When a browser opens OpenAlgo at the computer's network address
    Then it is treated as a device on the network

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/tests/proxy.rs "a_request_without_the_proxys_secret_is_not_proxied"
  # Test: src-tauri/src/server/tests/proxy.rs "a_forged_forwarding_header_from_another_peer_changes_nothing"
  @FR-SEC-25 @server
  Scenario: Only the server's own nginx names the visitor
    Given a server behind its own nginx
    When nginx passes a visitor on
    Then limits and bans apply to that visitor's address
    When another program on the server names a visitor
    Then the name is not believed

  # Source: src-tauri/src/server/tunnel.rs
  # Test: src-tauri/src/server/tunnel/tests.rs "only_the_public_routes_are_reachable_by_their_exact_shape"
  # Test: src-tauri/src/server/tunnel/tests.rs "the_app_its_sign_in_and_session_routes_stay_on_this_computer"
  @FR-SEC-25 @FR-SEC-29 @desktop
  Scenario: The tunnel opens the API and webhooks, not the app
    Given the trader has turned on the built-in tunnel
    When a caller on the internet uses the API or a webhook address
    Then the request reaches OpenAlgo
    When it asks for the app's pages or the sign-in
    Then the answer is 404

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/src/server/tests/security.rs "s03_a_banned_address_is_refused_on_every_surface"
  # Test: src-tauri/src/server/tests/security.rs "s03_a_ban_holds_in_every_spelling_of_the_address"
  @FR-SEC-26
  Scenario: A ban holds everywhere
    Given a network address the trader has banned
    When it opens a page, calls the API, sends a webhook or connects to the feed
    Then it is refused each time, however its address is written

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "bans_block_remote_addresses_until_unbanned"
  @FR-SEC-26 @FR-SEC-27
  Scenario: Banning and unbanning an address
    Given the trader is on the Security page
    When they ban a network address for 2 hours
    Then it is refused with "Access Denied: Your IP has been banned"
    And it is served again once the 2 hours have passed or the ban is lifted
    When they try to ban 127.0.0.1
    Then they are told "This is your own computer, so it cannot be banned."

  # Source: src-tauri/src/db/sqlite/monitor/bans.rs
  # Test: src-tauri/tests/it/webui_monitoring.rs "not_found_tracking_auto_ban_and_host_ban"
  @FR-SEC-26
  Scenario: An automatic ban ends by itself
    Given automatic bans are on, with no ban time set
    When a network address asks for more missing pages than the limit
    Then it is banned for 24 hours, not for ever

  # Source: src-tauri/src/db/sqlite/monitor/bans.rs
  # Test: src-tauri/src/server/tests/security.rs "s03_automatic_bans_never_ban_this_computer_or_the_tunnel"
  # Test: src-tauri/src/server/tests/security.rs "availability_guarantees_hold_on_every_surface"
  @FR-SEC-27
  Scenario: The trader's own way in is never banned
    Given automatic bans are on
    When this computer or the tunnel sends many wrong requests
    Then neither is banned
    And the trader's programs with the right key are still served

  # Source: src/pages/monitoring/SecurityDashboard.tsx
  # Test: src/pages/monitoring/SecurityDashboard.test.tsx "says the bans and the settings are not known, and offers no Save, until they are read"
  # Test: src/pages/monitoring/SecurityDashboard.test.tsx "takes an answer without the settings for a read that failed"
  # Test: src-tauri/tests/it/webui_monitoring.rs "security_data_that_could_not_be_read_is_an_error_never_the_defaults"
  @FR-SEC-35
  Scenario: The bans and the thresholds could not be read
    Given the request for the bans and the thresholds fails
    When the trader opens the Security page
    Then the page says they are not known, not that no address is banned
    And no thresholds are shown and Save Settings is not offered
    When the trader chooses Try again and the request succeeds
    Then their own thresholds are shown and can be saved

  # Source: src/pages/monitoring/SecurityDashboard.tsx
  # Test: src/pages/monitoring/SecurityDashboard.test.tsx "shows -- for counts it could not read"
  # Test: src/pages/monitoring/SecurityDashboard.test.tsx "never shows sign-ins and sessions it could not read as none"
  @FR-SEC-35
  Scenario: Another part of the Security page could not be read
    Given the requests for the counts, the sign-in history and the sessions fail
    When the trader opens the Security page
    Then the counts read -- and the lists say they are not known
    And rows read earlier stay, with the time they were read

  # Source: src-tauri/src/services/monitor.rs
  # Test: src-tauri/src/server/tests/auto_ban.rs "another_sites_page_never_gets_the_visitor_banned"
  # Test: src-tauri/src/server/tests/auto_ban.rs "a_signed_in_session_is_no_scanner"
  @FR-SEC-27
  Scenario: Another site cannot get the trader banned
    Given automatic bans are on
    When a page of another site makes the trader's browser ask for missing pages
    Then the trader's address is not counted

  # Source: src-tauri/src/server/host.rs
  # Test: src-tauri/src/server/tests.rs "cross_site_writes_and_foreign_hosts_are_blocked"
  @FR-SEC-28
  Scenario: A page of another site changes nothing
    Given the trader is signed in and has another site open
    When that site sends a change to OpenAlgo
    Then it is answered 403 and nothing changes
    When a request arrives under a host name that is not OpenAlgo's
    Then it is answered 400

  # Source: src-tauri/src/server/origin.rs
  # Test: src-tauri/src/server/tests.rs "cors_allows_only_the_app_origin"
  # Test: src-tauri/src/server/tests/origin.rs "a_credentialed_get_from_another_port_of_the_public_name_is_not_granted"
  @FR-SEC-28
  Scenario: A page of another site reads nothing
    Given the trader is signed in
    When a page of another site, or of another port of the same name, asks for data
    Then the browser is not allowed to hand it the answer

  # Source: src-tauri/src/server/middleware.rs
  # Test: src-tauri/src/server/tests/route_inventory.rs "every_session_write_needs_the_csrf_token"
  @FR-SEC-28
  Scenario: Every change needs the page's own token
    Given a signed-in browser
    When any changing route is called without the session's CSRF token
    Then it is refused before anything runs

  # Source: src-tauri/src/server/routes/mod.rs
  # Test: src-tauri/src/server/tests.rs "every_user_route_rejects_without_a_signed_in_session"
  # Test: src-tauri/src/server/tests.rs "public_route_list_is_exactly_the_reviewed_one"
  @FR-SEC-29
  Scenario: Pages and their data need a sign-in
    Given a browser that is not signed in
    When it calls any route outside the reviewed public list
    Then it is refused
    And a new public route cannot be added without changing that list

  # Source: src-tauri/src/server/api_v1/
  # Test: src-tauri/src/server/tests/route_inventory.rs "every_api_route_refuses_a_wrong_or_missing_key"
  # Test: src-tauri/src/server/tests/route_inventory.rs "the_api_routes_without_a_key_hold_nothing_of_the_account"
  @FR-SEC-29
  Scenario: The API needs the key
    Given an API client without the key or with a wrong one
    When it calls each /api/v1 route
    Then it is refused
    And the few routes that need no key say nothing about the account

  # Source: src-tauri/src/device_auth/settings.rs
  # Test: src-tauri/src/device_auth/settings/tests.rs "a_fresh_database_has_it_off_with_trading_allowed"
  # Test: src-tauri/src/server/tests/device_oauth.rs "while_off_nothing_starts_or_refreshes_but_a_device_signs_itself_out"
  @FR-SEC-30
  Scenario: Device sign-in is off until the trader turns it on
    Given a new installation
    When a phone asks for a sign-in code
    Then it gets none
    And a phone connected earlier can still sign itself out

  # Source: src-tauri/src/device_auth/service/devices.rs
  # Test: src-tauri/src/server/tests/devices_api.rs "while_off_nothing_is_approved_but_devices_are_listed_and_signed_out"
  # Test: src/pages/ConnectedDevices.test.tsx "still lists the devices while it is off, and signs them out"
  @FR-SEC-30
  Scenario: Devices can be signed out while device sign-in is off
    Given a connected phone, and device sign-in turned off
    When the trader opens Connected devices
    Then the phone is listed and can be signed out
    And no new device can be approved

  # Source: src-tauri/src/device_auth/service/approval.rs
  # Test: src-tauri/src/server/tests/device_oauth.rs "code_approve_token_refresh_and_revoke"
  # Test: src-tauri/src/device_auth/service/tests/approvals.rs "approval_needs_a_fresh_password"
  @FR-SEC-31
  Scenario: Connecting a phone
    Given device sign-in is on and a phone shows its code
    When the trader opens the approval page and the last password check is older than 10 minutes
    Then they enter the password before they can approve
    When they approve
    Then the phone is connected and listed under Connected devices

  # Source: src-tauri/src/device_auth/catalogue.rs
  # Test: src-tauri/src/server/tests/devices_api.rs "the_catalogue_lists_the_scopes_and_what_the_page_must_ask"
  # Test: src/pages/DeviceApprove.test.tsx "offers the asked-for scopes from the catalogue, with Trading unticked"
  @FR-SEC-31
  Scenario: Trading is never ticked in advance
    Given a phone that asks for prices, the account and trading
    When the trader opens the approval page
    Then Trading is offered and not ticked

  # Source: src-tauri/src/device_auth/service/approval.rs
  # Test: src-tauri/src/device_auth/service/tests/approvals.rs "a_different_network_needs_the_typed_code_and_three_wrong_codes_deny"
  # Test: src-tauri/src/device_auth/service/tests/approvals.rs "lookup_on_a_different_network_hides_the_code"
  @FR-SEC-31
  Scenario: A request from another network needs the code from the device
    Given a sign-in request from another network than the trader's
    When the trader opens the approval page
    Then the code is not shown and has to be typed from the device
    And after 3 wrong codes the request is denied

  # Source: src-tauri/src/device_auth/service/approval.rs
  # Test: src-tauri/src/server/tests/devices_api.rs "wrong_passwords_are_refused_and_five_lock_approvals"
  @FR-SEC-31
  Scenario: Wrong passwords stop approvals for a while
    Given the approval page asks for the password
    When 5 wrong ones are entered
    Then approvals are locked for 15 minutes

  # Source: src-tauri/src/device_auth/guard.rs
  # Test: src-tauri/src/server/tests/device_api_gate.rs "a_device_reaches_its_endpoint_with_the_accounts_key"
  # Test: src-tauri/src/server/tests/device_feed.rs "a_device_is_held_to_its_scopes_and_the_action_table"
  @FR-SEC-32
  Scenario: A device is held to what it was allowed
    Given a phone allowed to read prices only
    When it asks for prices
    Then it is served
    When it asks for funds
    Then it is refused and told that Account was not ticked

  # Source: src-tauri/src/device_auth/guard.rs
  # Test: src-tauri/src/server/tests/device_api_gate.rs "unmapped_endpoints_head_and_not_for_devices_are_refused"
  @FR-SEC-32
  Scenario: A device cannot leave sandbox mode or enter it
    Given a connected phone
    When it asks to switch analyzer mode
    Then it is refused and the mode is unchanged

  # Source: src-tauri/src/device_auth/guard.rs
  # Test: src-tauri/src/server/tests/device_api_gate.rs "the_key_never_reaches_a_response_or_an_order_log"
  @FR-SEC-32
  Scenario: The API key stays out of a device's answers and the logs
    Given a phone that reads funds and places a sandbox order
    Then none of the answers holds the API key
    And no log holds it either

  # Source: src-tauri/src/device_auth/service/refresh.rs
  # Test: src-tauri/src/device_auth/service/tests/grants.rs "refresh_rotates"
  # Test: src-tauri/src/device_auth/service/tests/grants.rs "a_second_presentation_within_the_grace_is_reuse"
  @FR-SEC-33
  Scenario: A copied device token ends the device's sign-in
    Given a phone that has renewed its sign-in
    When the token it already used turns up again and again
    Then the phone is signed out and has to be approved again

  # Source: src-tauri/src/device_auth/service/refresh.rs
  # Test: src-tauri/src/device_auth/service/tests/grants.rs "a_trading_device_ends_after_90_days"
  @FR-SEC-33
  Scenario: A device that may trade signs in again after 90 days
    Given a phone allowed to trade that is used every day
    When 90 days have passed since it was approved
    Then it has to be approved again

  # Source: src-tauri/src/device_auth/service/sign_out.rs
  # Test: src-tauri/src/server/tests/device_feed.rs "a_sign_out_or_the_switch_turned_off_closes_the_device_4403"
  # Test: src-tauri/src/device_auth/service/tests/signout.rs "sign_out_revokes_the_device_and_its_tokens_and_the_cache"
  @FR-SEC-34
  Scenario: Signing a phone out takes effect at once
    Given two phones that stream prices
    When the trader signs one out
    Then its connection closes at once with code 4403
    And the other phone goes on
    When the trader turns device sign-in off
    Then the other phone's connection closes too
    And an API client on the feed goes on

  # Source: src-tauri/src/device_auth/service/sign_out.rs
  # Test: src-tauri/src/device_auth/service/tests/signout.rs "a_logout_or_a_new_api_key_leaves_every_device_signed_in"
  # Test: src-tauri/src/server/tests/evals_login.rs "device_grant_survives_the_daily_logout"
  @FR-SEC-34
  Scenario: The daily logout does not disconnect a phone for good
    Given a connected phone
    When the trader logs out, or makes a new API key
    Then the phone needs no new approval

  # Source: src-tauri/src/device_auth/service/sign_out.rs
  # Test: src-tauri/src/device_auth/service/tests/signout.rs "a_fresh_start_signs_every_device_out_and_drops_the_key"
  @FR-SEC-34
  Scenario: A fresh start disconnects every phone
    Given connected phones
    When the trader starts fresh with a new password
    Then every phone is signed out
