#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the installers' account steps
# (server/install/lib/common.sh, docs/server-build.md W6) never leave a site
# serving the open setup form against the operator's choice, with the
# server commands, systemd and Docker stubbed:
#
# - by default the install ends telling the trader to open the site now;
# - with --setup-link, a rerun after an install interrupted before its link
#   was made (the instance's files already written) makes the link before
#   the instance is started, and prints it;
# - with --setup-link, a link that cannot be made, early or at the end,
#   stops the instance and the install;
# - a scripted account (--admin-user) that cannot be created stops the
#   install with the instance stopped, never falling back to the form;
# - a rerun with --admin-user creates the account before anything starts
#   the instance, and an account already there counts as done;
# - every refusal takes the instance offline so that it stays off after a
#   reboot (the unit disabled), and says loudly when it could not.
#
#   server/ci/test-account-step.sh

# The stubs and cases are called indirectly (by common.sh and by run).
# shellcheck disable=SC2329
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source-path=SCRIPTDIR source=../install/lib/common.sh
. "${here}/../install/lib/common.sh"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
OPENALGO_CONF_DIR="${tmp}/etc"
OPENALGO_DOCKER_ROOT="${tmp}/opt"
mkdir -p "$OPENALGO_CONF_DIR" "$OPENALGO_DOCKER_ROOT"
calls="${tmp}/calls"
# What the stubbed server commands answer: ok or fail.
LINK=ok SETUP=ok
# Whether the stubbed instance still waits for its account, asks for its
# link (what /auth/check-setup would say), and runs.
NEEDS=1 ASKS=0 RUNNING=0

# ---- stubs (they replace common.sh's functions of the same name; the
# server commands run in a command substitution, so they change no state)
run_server_command() {
    echo "server $3" >> "$calls"
    case "$3" in
        setup-link)
            [ "$LINK" = ok ] || { echo "The setup link could not be saved."; return 1; }
            echo "Open this link in your browser to create your OpenAlgo account: https://${OPENALGO_TEST_DOMAIN}/setup#$(printf 'A%.0s' {1..43})"
            ;;
        setup)
            cat > /dev/null
            case "$SETUP" in
                ok) echo "The account trader was created." ;;
                exists) echo "An account already exists in /data. Nothing was changed." ;;
                *) echo "The password does not meet the rules."; return 1 ;;
            esac
            ;;
    esac
}
stop_instance() { echo "stop $1" >> "$calls"; }
start_and_wait() { echo "start $1" >> "$calls"; }
ensure_proxy_secret() { :; }
needs_account() { [ "$NEEDS" = 1 ]; }
systemctl() { echo "systemctl $*" >> "$calls"; }
instance_running() { [ "$RUNNING" = 1 ]; }
asks_for_setup_link() { [ "$ASKS" = 1 ]; }

OPENALGO_TEST_DOMAIN=algo.ci.test
# The instance an interrupted run left: its files written, never started.
printf 'HTTP_PORT=5000\nWS_PORT=8765\n' > "${OPENALGO_CONF_DIR}/main.conf"
printf '%s\n' "$OPENALGO_TEST_DOMAIN" > "${OPENALGO_CONF_DIR}/main.domain"

fail=0
bad() { echo "::error::$1"; fail=1; }
ok() { echo "ok: $1"; }
# Runs "$@" in a subshell (die exits it): its status; what it said in $tmp/said.
run() {
    : > "$calls"
    local rc=0
    ( "$@" ) > "${tmp}/said" 2>&1 || rc=$?
    return "$rc"
}

# The default: no link, the closing instruction.
default_end() { SETUP_LINK=0; print_account_step main "$OPENALGO_TEST_DOMAIN"; }
if run default_end && grep -q "Open https://${OPENALGO_TEST_DOMAIN}/ now and create your OpenAlgo account. Until you do, anyone who opens the site can create it." "${tmp}/said" \
    && ! grep -q "server setup-link" "$calls"; then
    ok "the default install ends telling the trader to create the account now"
else
    bad "The default account step said: $(cat "${tmp}/said")"
fi

# --setup-link, rerun after an interrupted install: the link before the start.
rerun_with_link() {
    SETUP_LINK=1
    create_native_instance main "$OPENALGO_TEST_DOMAIN"
    start_and_wait main
    print_account_step main "$OPENALGO_TEST_DOMAIN"
}
if run rerun_with_link && [ "$(head -n 2 "$calls" | tr '\n' ' ')" = "server setup-link start main " ] \
    && grep -q "/setup#" "${tmp}/said" && ! grep -q "anyone who opens the site" "${tmp}/said"; then
    ok "a rerun with --setup-link makes the link before the instance starts, and prints it"
else
    bad "The rerun with --setup-link did: $(tr '\n' ' ' < "$calls"); said: $(cat "${tmp}/said")"
fi

# --setup-link, the link cannot be made before the start.
early_fails() { SETUP_LINK=1 LINK=fail; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
offline="systemctl disable --now openalgo@main"
if ! run early_fails && grep -qx "$offline" "$calls" && ! grep -q "^start" "$calls"; then
    ok "no link before the start: the instance stays stopped and the install stops"
else
    bad "A link that could not be made before the start did: $(tr '\n' ' ' < "$calls")"
fi

# --setup-link, the link cannot be made at the end on a running instance
# that does not ask for one.
late_fails() { SETUP_LINK=1 LINK=fail; print_account_step main "$OPENALGO_TEST_DOMAIN"; }
if ! run late_fails && grep -qx "$offline" "$calls" && grep -q "left stopped" "${tmp}/said"; then
    ok "no link at the end: the instance is stopped and the install stops"
else
    bad "A link that could not be made at the end did: $(tr '\n' ' ' < "$calls"); said: $(cat "${tmp}/said")"
fi

# A scripted account that fails: never the open form.
ADMIN_USER=trader ADMIN_EMAIL=trader@example.com ADMIN_PASSWORD='Ci-Password-1!'
scripted_fails() { SETUP_LINK=0 SETUP=fail; print_account_step main "$OPENALGO_TEST_DOMAIN"; }
if ! run scripted_fails && grep -qx "$offline" "$calls" && ! grep -q "^start" "$calls" \
    && grep -q "was not created" "${tmp}/said" && ! grep -q "anyone who opens the site" "${tmp}/said"; then
    ok "a scripted account that fails leaves the instance stopped and the install stops"
else
    bad "A scripted account that failed did: $(tr '\n' ' ' < "$calls"); said: $(cat "${tmp}/said")"
fi
scripted_fails_first() { SETUP=fail; scripted_account native main; start_and_wait main; }
if ! run scripted_fails_first && grep -qx "$offline" "$calls" && ! grep -q "^start" "$calls"; then
    ok "a scripted account that fails before the first start stops the install before it"
else
    bad "A scripted account that failed before the first start did: $(tr '\n' ' ' < "$calls")"
fi

# A rerun with --admin-user: the account before anything starts the
# instance; stopped first if it runs while waiting for its account; left
# alone if it runs with its account.
rerun_scripted() { SETUP_LINK=0 SETUP=ok; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if run rerun_scripted && [ "$(tr '\n' ' ' < "$calls")" = "server setup start main " ]; then
    ok "a rerun with --admin-user creates the account before the instance starts"
else
    bad "A rerun with --admin-user did: $(tr '\n' ' ' < "$calls")"
fi
rerun_scripted_running() { RUNNING=1; rerun_scripted; }
if run rerun_scripted_running && [ "$(head -n 2 "$calls" | tr '\n' ' ')" = "stop main server setup " ]; then
    ok "a running instance still waiting for its account is stopped before the account is created"
else
    bad "A rerun with --admin-user on a running instance did: $(tr '\n' ' ' < "$calls")"
fi
rerun_scripted_done() { RUNNING=1 NEEDS=0; rerun_scripted; }
if run rerun_scripted_done && ! grep -q "^stop\|server setup" "$calls"; then
    ok "a running instance with its account is left alone"
else
    bad "A rerun with --admin-user on an instance with its account did: $(tr '\n' ' ' < "$calls")"
fi
rerun_scripted_exists() { SETUP=exists; scripted_account native main; echo "still running the install"; }
if run rerun_scripted_exists && grep -q "still running the install" "${tmp}/said"; then
    ok "an account already there counts as done"
else
    bad "An account already there stopped the install: $(cat "${tmp}/said")"
fi

# A refusal that cannot stop the instance says so.
cannot_stop() { RUNNING=1 SETUP=fail; scripted_account native main; }
if ! run cannot_stop && grep -q "WARNING: main could not be stopped" "${tmp}/said"; then
    ok "an instance that could not be stopped is reported loudly"
else
    bad "An instance that could not be stopped was not reported: $(cat "${tmp}/said")"
fi
grep -qF "Ci-Password-1!" "${tmp}/said" && bad "The password was printed."

exit "$fail"
