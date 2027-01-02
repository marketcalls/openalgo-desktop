Feature: Signing in to OpenAlgo
  One trader creates one account, signs in with a password (and a code when
  they want one), and is never kept out by somebody else's guesses.

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests.rs "setup_login_logout_lifecycle_like_the_web"
  @FR-SEC-01 @FR-SEC-03 @desktop
  Scenario: The first start creates the account, once
    Given a new installation on the trader's computer
    When the trader signs in before creating an account
    Then they are sent to the setup page
    When they choose the password "weak"
    Then the form says "Password must be at least 8 characters long"
    When they choose a password that meets the rules
    Then the account is created
    And a second setup is refused

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "two_first_visitors_create_one_account"
  @FR-SEC-01 @server
  Scenario: Two first visitors create one account
    Given a server on which nobody has created the account
    When two browsers send the setup form at the same moment
    Then one account exists
    And the other browser is refused

  # Source: src-tauri/src/security/account_rules.rs
  # Test: src-tauri/src/server/tests/security.rs "s05_setup_needs_the_page_token_and_this_computer"
  @FR-SEC-02
  Scenario: Another site cannot create the account
    Given an installation without an account
    When a page of another site sends the setup form
    Then it is refused
    And no account exists
    When a form arrives without the page's own token
    Then it is refused

  # Source: src-tauri/src/security/account_rules.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "a_fresh_server_is_set_up_from_the_form_like_the_web"
  @FR-SEC-02 @server
  Scenario: A fresh server is set up from the browser
    Given a server installed a minute ago
    When the owner opens the site and fills in the setup form
    Then the account is created
    And the owner signs in with it

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests/security.rs "s02_unknown_names_and_wrong_passwords_are_indistinguishable"
  @FR-SEC-04
  Scenario Outline: Failed sign-ins look alike
    Given an account
    When someone signs in with <what>
    Then the answer is "Invalid credentials"
    And nothing in it says which part was wrong

    Examples:
      | what                                |
      | a user name that does not exist     |
      | the right user name, wrong password |

  # Source: src-tauri/src/security/sign_in.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "nobody_but_the_app_window_can_tell_a_right_password_from_a_wrong_one"
  @FR-SEC-04 @desktop
  Scenario: While an earlier build's keys wait, no browser learns which password is right
    Given the keys of an earlier build still have to be moved
    When a browser, a network device or a tunnel caller signs in
    Then the right password, a wrong one and an unknown name get one answer

  # Source: src-tauri/src/session/web.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "sign_in_starts_a_fresh_session"
  # Test: src-tauri/src/session/web.rs "rotate_changes_id_and_keeps_csrf"
  @FR-SEC-05
  Scenario: A cookie from before the sign-in is worth nothing
    Given a browser with a cookie from the sign-in page
    When the trader signs in from it
    Then the browser gets a new cookie
    And the old one is not signed in

  # Source: src-tauri/src/server/routes/auth.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "a_password_alone_signs_in_while_two_factor_is_off"
  @FR-SEC-06 @FR-SEC-18 @server
  Scenario: The password is enough while two-factor sign-in is off
    Given an account whose owner has not turned on two-factor sign-in
    When the owner signs in with the password
    Then they are signed in
    And the keys are unlocked

  # Source: src-tauri/src/server/routes/auth.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "every_sign_in_asks_for_the_code_once_two_factor_is_on"
  @FR-SEC-06
  Scenario: With two-factor sign-in on, the password alone opens nothing
    Given an account with two-factor sign-in on
    When the owner enters the right password
    Then they are asked for the code
    And the keys stay locked and no page is signed in
    When they enter a wrong code
    Then the keys stay locked
    When they enter the code their app shows
    Then they are signed in

  # Source: src/pages/Login.tsx
  # Test: src/pages/Login.test.tsx "asks for the authenticator code first when two-factor sign-in is on"
  @FR-SEC-06
  Scenario: The sign-in page asks for the authenticator code
    Given an account with two-factor sign-in on
    When the trader submits the right password
    Then the page asks for the authenticator code before it goes anywhere

  # Source: src-tauri/src/security/totp.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "totp_code_works_once"
  @FR-SEC-07
  Scenario: A code signs in once
    Given a code that has just signed the trader in
    When the same code is entered again
    Then it is refused

  # Source: src-tauri/src/security/totp.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "totp_window_is_bounded"
  # Test: src-tauri/src/security/totp.rs "verify_accepts_adjacent_step_only"
  @FR-SEC-07
  Scenario: An old code is refused
    Given two-factor sign-in is on
    When the trader enters a code from two minutes ago
    Then it is refused
    When they enter the code of the 30 seconds just past
    Then it is accepted

  # Source: src-tauri/src/session/web.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "totp_step_cannot_be_skipped"
  # Test: src-tauri/src/session/web.rs "an_abandoned_code_step_lets_its_keys_go"
  @FR-SEC-07
  Scenario: A sign-in left at the code step lapses
    Given a trader who entered the password and then walked away
    When 5 minutes have passed
    Then the code step is over and the password has to be entered again

  # Source: src-tauri/src/services/two_factor_service.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "profile_turns_two_factor_on_with_the_password_and_a_code"
  @FR-SEC-08 @server
  Scenario: Turning two-factor sign-in on takes the password and a code
    Given the owner is on Profile with two-factor sign-in off
    When they ask to turn it on without the password
    Then it is refused and no key is shown
    When they enter the password
    Then a new key and its QR code are shown
    When they enter a code from the app that holds this key
    Then two-factor sign-in is on
    And turning it off takes the password and a code

  # Source: src-tauri/src/services/two_factor_service.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "a_stored_authenticator_is_never_replaced_with_the_password_alone"
  @FR-SEC-08 @server
  Scenario: The password alone does not swap the authenticator
    Given two-factor sign-in is on
    When someone with the password asks for a new authenticator
    Then it is refused until two-factor sign-in has been turned off with a code

  # Source: src-tauri/src/server/ratelimit.rs
  # Test: src-tauri/src/server/tests.rs "login_is_throttled_per_ip"
  @FR-SEC-09
  Scenario: Fast guessing from one address is slowed down
    Given an address that tried to sign in 5 times within a minute
    When it tries again in the same minute
    Then it is told to wait a minute
    And even the right password is refused until then

  # Source: src-tauri/src/server/ratelimit.rs
  # Test: src-tauri/src/server/tests/security.rs "s02_local_guessing_waits_longer_each_time_up_to_five_minutes"
  # Test: src-tauri/src/server/ratelimit.rs "sign_in_backoff_doubles_and_is_capped_then_clears"
  @FR-SEC-09
  Scenario: Each further failure waits longer
    Given 5 failed sign-ins in a row from one address
    Then the next try waits 30 seconds
    And each further failure doubles the wait, up to 5 minutes
    When the right password is entered after the wait
    Then the trader is signed in and the wait is gone

  # Source: src-tauri/src/server/ratelimit.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "guesses_at_one_account_are_bounded"
  # Test: src-tauri/src/server/ratelimit.rs "the_account_takes_at_most_its_hourly_failures"
  @FR-SEC-10 @FR-SEC-11
  Scenario: Many addresses together get no more guesses
    Given failed sign-ins spread over many network addresses
    When 20 of them fell in one minute, or 100 in one hour
    Then the next unknown address has to wait
    And the trader still signs in on this computer

  # Source: src-tauri/src/server/sign_in_proofs.rs
  # Test: src-tauri/src/server/tests/owner_sign_in.rs "strangers_on_many_addresses_do_not_keep_the_owner_out"
  # Test: src-tauri/src/server/tests/evals_login.rs "the_owner_gets_in_while_the_accounts_budget_is_spent"
  @FR-SEC-11
  Scenario: Strangers cannot keep the owner out
    Given a browser from which the owner signed in last week
    And strangers who have spent the account's budget
    When the owner signs in from that browser
    Then the password is checked and the owner gets in

  # Source: src-tauri/src/server/sign_in_proofs.rs
  # Test: src-tauri/src/server/tests/owner_sign_in.rs "a_restart_keeps_the_owners_way_in"
  @FR-SEC-11
  Scenario: A restart does not take away the owner's way in
    Given a browser from which the owner signed in
    When OpenAlgo restarts while strangers keep guessing
    Then that browser still has its own budget
    And only digests of it were stored

  # Source: src-tauri/src/server/session_checks.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "a_stolen_session_is_signed_out_after_its_own_budget"
  @FR-SEC-12
  Scenario: A signed-in browser cannot be used to guess the password
    Given a browser that is signed in
    When 5 wrong passwords or codes are entered in it within an hour
    Then that browser is signed out
    And the trader is told why

  # Source: src-tauri/src/session/web.rs
  # Test: src-tauri/src/server/tests/evals_login.rs "sessions_capped_at_five"
  @FR-SEC-13
  Scenario: A sixth browser ends the oldest sign-in
    Given five browsers signed in one after the other
    When the trader signs in from a sixth
    Then five sessions are listed
    And the first browser is signed out

  # Source: src-tauri/src/session/boundary.rs
  # Test: src-tauri/src/server/tests.rs "daily_boundary_ends_the_broker_session_at_three_ist"
  # Test: src-tauri/src/session/boundary.rs "boundary_before_and_after_three"
  @FR-SEC-14
  Scenario: Sessions end at 03:00 IST
    Given a trader who signed in to OpenAlgo and the broker yesterday
    When it is 02:59 IST
    Then both sessions are valid
    When it is 03:00 IST
    Then the browser is signed out and the broker session has ended

  # Source: src-tauri/src/session/mod.rs
  # Test: src-tauri/src/session/mod.rs "a_crypto_session_has_no_daily_boundary"
  @FR-SEC-14
  Scenario: A crypto broker's session goes on past 03:00 IST
    Given a trader signed in to a crypto broker
    When it is 03:00 IST
    Then the broker session goes on

  # Source: src-tauri/src/session/boundary.rs
  # Test: src-tauri/src/server/tests/session_rollover.rs "a_cookie_from_before_the_boundary_is_not_signed_in"
  # Test: src-tauri/src/server/tests/session_rollover.rs "a_stale_session_cannot_keep_the_live_update_socket"
  # Test: src-tauri/src/server/tests/session_rollover.rs "the_session_status_of_an_expired_login_is_a_signed_out_one"
  # Test: src-tauri/src/server/tests/session_rollover.rs "an_expired_login_starts_no_broker_login"
  @FR-SEC-14
  Scenario: Yesterday's cookie is refused even before the daily job runs
    Given a computer that slept through 03:00 IST
    When a page sends the cookie from before 03:00 IST
    Then it is not signed in
    And it is not given the API key
    And it cannot begin a broker login
    And its live connection is not kept

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests.rs "setup_login_logout_lifecycle_like_the_web"
  # Test: src-tauri/src/server/tests/security.rs "s09_live_update_connection_is_closed_on_sign_out"
  @FR-SEC-15 @desktop
  Scenario: Logout ends everything the sign-in started
    Given a trader signed in to OpenAlgo and to a broker
    When they log out
    Then every browser is signed out
    And their live connections are closed
    And the broker's token is revoked

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "sec01_anonymous_logout_ends_only_its_own_session"
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "sec01_a_logout_link_from_elsewhere_ends_nothing"
  @FR-SEC-15
  Scenario: Nobody else can log the trader out
    Given a trader signed in to a broker
    When a page of another site opens the logout address
    And a browser that is not signed in logs out
    Then the trader stays signed in
    And the broker session goes on

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests.rs "change_password_signs_everyone_out"
  # Test: src-tauri/src/server/tests/credentials_lifecycle.rs "sec02_a_completed_change_moves_to_the_new_password"
  @FR-SEC-16
  Scenario: A new password signs every browser out
    Given the trader is signed in from several browsers
    When they change the password
    Then the old password no longer signs in
    And every browser has to sign in with the new one

  # Source: src-tauri/src/device_auth/service/sign_out.rs
  # Test: src-tauri/src/device_auth/service/tests/signout.rs "a_password_change_signs_every_device_out"
  # Test: src-tauri/src/device_auth/service/tests/signout.rs "a_device_sign_out_that_fails_refuses_the_password_change"
  @FR-SEC-16 @FR-SEC-34
  Scenario: A new password signs every device out
    Given a phone connected through device sign-in
    When the trader changes the password
    Then the phone is signed out
    And when it cannot be signed out, the password is not changed

  # Source: src-tauri/src/security/sign_in.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "a_new_install_never_touches_the_keychain"
  # Test: src-tauri/src/server/tests/evals_login.rs "totp_secret_is_sealed_at_rest"
  @FR-SEC-17 @FR-SEC-19
  Scenario: Keys are kept under the password, not in the system keychain
    Given a new installation
    When the trader creates the account and signs in
    Then the keys are stored wrapped under the password
    And the authenticator secret is stored encrypted
    And the system keychain is never asked

  # Source: src-tauri/src/security/mod.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "locked_before_sign_in_and_after_logout_every_surface_refuses"
  @FR-SEC-18
  Scenario Outline: Nothing trades until the trader signs in
    Given OpenAlgo has just started, or the trader has logged out
    When <who> calls
    Then <answer>

    Examples:
      | who                              | answer                          |
      | an API client with the right key | it is answered 503              |
      | an AI client with a right token  | it is answered 503              |
      | a webhook with the right address | it is answered 503              |
      | a client on the feed             | it is told that OpenAlgo is locked |

  # Source: src-tauri/src/security/mod.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "quitting_wipes_the_keys"
  @FR-SEC-18
  Scenario: Quitting takes the keys out of memory
    Given a signed-in trader
    When OpenAlgo quits
    Then the unlocked keys are wiped

  # Source: src-tauri/src/security/migration.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "keychain_keys_move_once_and_the_keychain_is_never_read_again"
  # Test: src-tauri/src/server/tests/key_vault.rs "a_wrong_password_moves_nothing"
  @FR-SEC-19 @desktop
  Scenario: An earlier build's keys move once
    Given an account whose keys an earlier build kept in the system keychain
    When a wrong password is entered
    Then nothing is moved
    When the trader signs in, in the app window
    Then the keys are wrapped under the password
    And the keychain is never read again

  # Source: src-tauri/src/security/migration.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "an_unreadable_keychain_offers_retry_and_start_fresh"
  # Test: src/pages/Login.test.tsx "retries the keychain with what was typed, then signs in"
  @FR-SEC-20 @desktop
  Scenario: The keychain does not answer
    Given an account whose keys are still in the system keychain
    When the trader signs in and the keychain refuses
    Then the trader can try again or start fresh
    And nothing has been deleted

  # Source: src-tauri/src/security/migration.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "missing_keychain_keys_offer_only_a_fresh_start"
  @FR-SEC-20 @desktop
  Scenario: The keychain has no keys for this account
    Given an account whose keys are gone from the system keychain
    When the trader signs in
    Then only a fresh start is offered

  # Source: src-tauri/src/security/account_rules.rs
  # Test: src-tauri/src/server/tests.rs "the_reset_by_authenticator_code_is_retired"
  # Test: src-tauri/src/server/tests/security.rs "s01_account_reset_is_not_reachable_over_http"
  @FR-SEC-21
  Scenario: No page can reset the password
    Given a trader who forgot the password
    When any page or program asks over HTTP to reset it
    Then nothing is reset

  # Source: src-tauri/src/commands/mod.rs
  # Test: src-tauri/src/commands/mod.rs "only_the_main_window_on_the_app_page_may_reset"
  # Test: src/components/auth/StartFreshCard.test.tsx "in a browser tab explains where to go and offers no form"
  @FR-SEC-21 @desktop
  Scenario: Starting fresh belongs to the app window
    Given a trader who forgot the password
    When they open the reset page in a browser tab
    Then the page sends them to the OpenAlgo window and offers no form
    And only the app's own page in that window can start fresh

  # Source: src-tauri/src/services/auth_service.rs
  # Test: src-tauri/src/server/tests/key_vault.rs "a_new_password_without_the_old_one_drops_only_encrypted_values"
  # Test: src/components/auth/StartFreshCard.test.tsx "says in trader words what stays and what is set up again"
  @FR-SEC-22
  Scenario: Starting fresh keeps what is not secret
    Given an account with broker keys, an API key and an authenticator
    When the trader starts fresh with a new password
    Then the account name, settings and history are kept
    And the broker keys, the old API key and the authenticator are gone
    And a new API key is ready
    And the page said so before they confirmed
