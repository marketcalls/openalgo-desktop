#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the installers' account steps
# (server/install/lib/common.sh, docs/server-build.md W6) never leave a site
# serving the open setup form against the operator's choice. The server
# commands, the setup check, systemctl and Docker are stubbed; every case
# runs under set -e, as the installers do.
#
# - by default the install ends telling the trader to open the site now;
# - with --setup-link, a rerun after an install interrupted before its link
#   was made (the instance's files already written) makes the link before
#   the instance is started, and prints it;
# - with --setup-link, a link that cannot be made, early or at the end,
#   takes the instance offline and stops the install;
# - a scripted account (--admin-user) that cannot be created does the same,
#   never falling back to the form;
# - a rerun with --admin-user creates the account before anything starts
#   the instance; a running instance is left alone only when it says it has
#   its account, and an account already there counts as done;
# - offline means the unit disabled, and a marker that keeps every start
#   (the installer's, openalgo-ctl's, update.sh's) refusing until a run
#   makes the account or the link; a stop that failed is reported loudly;
# - a marker that cannot be written leaves a second block that every start
#   honours and only a made account or link lifts: a native unit masked, a
#   Docker instance's own marker.
#
#   server/ci/test-account-step.sh

# The stubs and cases are called indirectly (by common.sh and by run).
# shellcheck disable=SC2329
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source-path=SCRIPTDIR source=../install/lib/common.sh
. "${here}/../install/lib/common.sh"
# openalgo-ctl too, for cmd_restart (its main does not run when sourced).
# shellcheck source=/dev/null # checked on its own
. "${here}/../install/openalgo-ctl"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
OPENALGO_CONF_DIR="${tmp}/etc"
OPENALGO_DOCKER_ROOT="${tmp}/opt"
mkdir -p "$OPENALGO_CONF_DIR" "$OPENALGO_DOCKER_ROOT"
calls="${tmp}/calls"
# What the stubbed server commands answer: ok, fail, or exists (setup-link:
# exit code 3; setup: success, as openalgo-server answers), or for
# setup-link "noise": a failure whose text says "already exists".
LINK=ok SETUP=ok
# What /auth/check-setup says: whether the instance still waits for its
# account and asks for its link, or no answer at all (CHECK=none).
NEEDS=1 ASKS=0 CHECK=answer
# Whether the instance runs, and what systemctl returns.
RUNNING=0 SYSTEMCTL_RC=0
START="systemctl enable --now openalgo@main"
STOP="systemctl stop openalgo@main"
OFFLINE="systemctl disable --now openalgo@main"
MARKER="${OPENALGO_CONF_DIR}/offline/main"

# ---- stubs (they replace common.sh's functions of the same name; the
# server commands run in a command substitution, so they change no state)
run_server_command() {
    echo "server $3" >> "$calls"
    case "$3" in
        setup-link)
            case "$LINK" in
                exists) echo "The account already exists, so no setup link was made."; return 3 ;;
                noise) echo "Error response from daemon: volume already exists"; return 1 ;;
                fail) echo "The setup link could not be saved."; return 1 ;;
            esac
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
check_setup() {
    [ "$CHECK" = answer ] || return 7
    local needs=false asks=false
    [ "$NEEDS" = 1 ] && needs=true
    [ "$ASKS" = 1 ] && asks=true
    printf '{"status": "success", "needs_setup": %s, "needs_setup_link": %s}\n' "$needs" "$asks"
}
# systemctl keeps a unit's mask in a file, so it lasts across cases.
systemctl() {
    echo "systemctl $*" >> "$calls"
    case "$1" in
        mask) : > "${tmp}/masked" ;;
        unmask) rm -f "${tmp}/masked" ;;
        is-enabled) if [ -e "${tmp}/masked" ]; then echo masked; else echo enabled; fi ;;
    esac
    return "$SYSTEMCTL_RC"
}
compose() { echo "compose $*" >> "$calls"; }
instance_running() { [ "$RUNNING" = 1 ]; }
wait_for_app() { return 0; }
ensure_proxy_secret() { :; }

OPENALGO_TEST_DOMAIN=algo.ci.test
# The instance an interrupted run left: its files written, never started.
printf 'HTTP_PORT=5000\nWS_PORT=8765\n' > "${OPENALGO_CONF_DIR}/main.conf"
printf '%s\n' "$OPENALGO_TEST_DOMAIN" > "${OPENALGO_CONF_DIR}/main.domain"
# A Docker instance beside it.
mkdir -p "${OPENALGO_DOCKER_ROOT}/dock"
printf 'ports: ["127.0.0.1:5001:5000"]\n' > "${OPENALGO_DOCKER_ROOT}/dock/docker-compose.yaml"
printf '%s\n' "$OPENALGO_TEST_DOMAIN" > "${OPENALGO_DOCKER_ROOT}/dock/domain"
DOCK_MARKER="${OPENALGO_DOCKER_ROOT}/dock/.offline"

fail=0
bad() { echo "::error::$1"; fail=1; }
ok() { echo "ok: $1"; }
# What was done, without the mask checks (kept_offline, back_online).
did() { grep -v '^systemctl is-enabled' "$calls" | tr '\n' ' ' || true; }
first2() { grep -v '^systemctl is-enabled' "$calls" | sed -n 1,2p | tr '\n' ' ' || true; }
# Runs case <name> in a new bash under set -euo pipefail, as the
# installers run (a subshell would not do: bash ignores set -e in anything
# called from an `if`, as run is), with these functions and settings: its
# status; what it said in $tmp/said. Each case starts with no offline
# marker unless KEEP_MARKER=1.
run() {
    : > "$calls"
    [ "${KEEP_MARKER:-0}" = 1 ] || rm -rf "${OPENALGO_CONF_DIR}/offline" "${tmp}/masked" "$DOCK_MARKER"
    local rc=0
    bash -c "set -euo pipefail
        . '${here}/../install/lib/common.sh'
        $(declare -f)
        $(declare -p tmp OPENALGO_CONF_DIR OPENALGO_DOCKER_ROOT calls LINK SETUP NEEDS ASKS CHECK \
            RUNNING SYSTEMCTL_RC OPENALGO_TEST_DOMAIN ADMIN_USER ADMIN_EMAIL ADMIN_PASSWORD)
        $1" > "${tmp}/said" 2>&1 || rc=$?
    return "$rc"
}

# The default: no link, the closing instruction.
default_end() { SETUP_LINK=0; print_account_step main "$OPENALGO_TEST_DOMAIN"; }
if run default_end && grep -q "Open https://${OPENALGO_TEST_DOMAIN}/setup now and create your OpenAlgo account. Until you do, anyone who opens the site can create it." "${tmp}/said" \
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
    ASKS=1
    print_account_step main "$OPENALGO_TEST_DOMAIN"
}
if run rerun_with_link && [ "$(first2)" = "server setup-link ${START} " ] \
    && grep -q "/setup#" "${tmp}/said" && ! grep -q "anyone who opens the site" "${tmp}/said"; then
    ok "a rerun with --setup-link makes the link before the instance starts, and prints it"
else
    bad "The rerun with --setup-link did: $(did); said: $(cat "${tmp}/said")"
fi

# --setup-link, the link cannot be made before the start.
early_fails() { SETUP_LINK=1 LINK=fail; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if ! run early_fails && grep -qx "$OFFLINE" "$calls" && ! grep -qx "$START" "$calls" && [ -e "$MARKER" ]; then
    ok "no link before the start: the instance is taken offline and the install stops"
else
    bad "A link that could not be made before the start did: $(did)"
fi

# Only openalgo-server's exit code says the account exists, never a text.
link_exists() { SETUP_LINK=1 LINK=exists; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if run link_exists && grep -qx "$START" "$calls" && [ ! -e "$MARKER" ]; then
    ok "an account that exists (exit code 3) needs no link, and the instance starts"
else
    bad "An account that exists did: $(did); said: $(cat "${tmp}/said")"
fi
link_noise() { SETUP_LINK=1 LINK=noise; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if ! run link_noise && grep -qx "$OFFLINE" "$calls" && ! grep -qx "$START" "$calls" && [ -e "$MARKER" ]; then
    ok "a failure whose text says \"already exists\" is a failure"
else
    bad "A failure saying \"already exists\" did: $(did)"
fi

# A mark that cannot be written: nothing is attempted, the unit is masked.
unwritable() { : > "${OPENALGO_CONF_DIR}/offline"; SETUP_LINK=1; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if ! run unwritable && ! grep -q "server setup-link" "$calls" && grep -qx "systemctl mask openalgo@main" "$calls" \
    && ! grep -qx "$START" "$calls" && grep -q "WARNING: .* could not be written" "${tmp}/said"; then
    ok "a marker that cannot be written stops the install and masks the unit"
else
    bad "A marker that could not be written did: $(did); said: $(cat "${tmp}/said")"
fi
# The masked unit is the block now: no start, nothing unmasked, until an
# account step succeeds.
masked_start() { SETUP_LINK=0; start_and_wait main; }
if [ -e "${tmp}/masked" ] && ! KEEP_MARKER=1 run masked_start && ! grep -q "^systemctl \(unmask\|enable\|start\)" "$calls" \
    && grep -q "sudo systemctl unmask openalgo@main" "${tmp}/said"; then
    ok "a masked unit is not started or unmasked by a rerun without the account options"
else
    bad "A masked unit, rerun without the account options, did: $(did); said: $(cat "${tmp}/said")"
fi
masked_restart() { cmd_restart main; }
if ! KEEP_MARKER=1 run masked_restart && ! grep -q "^systemctl \(unmask\|enable\|start\)" "$calls"; then
    ok "openalgo-ctl restart refuses a masked unit"
else
    bad "openalgo-ctl restart on a masked unit did: $(did)"
fi
rm -f "${OPENALGO_CONF_DIR}/offline"
masked_then_link() { SETUP_LINK=1; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if KEEP_MARKER=1 run masked_then_link && [ ! -e "${tmp}/masked" ] \
    && [ "$(grep -v '^systemctl is-enabled' "$calls" | tr '\n' ' ')" = "server setup-link systemctl unmask openalgo@main ${START} " ]; then
    ok "a made setup link lifts the mask, and then the instance starts"
else
    bad "A made setup link on a masked unit did: $(did)"
fi

# Docker: the instance's own marker is the block.
rm -rf "${OPENALGO_CONF_DIR}/offline"
: > "${OPENALGO_CONF_DIR}/offline"
dock_unwritable() { SETUP_LINK=1; issue_setup_link_early docker dock "$OPENALGO_TEST_DOMAIN"; start_and_wait dock; }
if ! KEEP_MARKER=1 run dock_unwritable && [ -e "$DOCK_MARKER" ] && grep -qx "compose dock down" "$calls" \
    && ! grep -q "compose dock up" "$calls" && grep -q "so only ${DOCK_MARKER} keeps dock" "${tmp}/said"; then
    ok "Docker: a marker that cannot be written leaves the instance's own marker, and the warning names it"
else
    bad "Docker, a marker that could not be written, did: $(did); said: $(cat "${tmp}/said")"
fi
dock_start() { SETUP_LINK=0; start_and_wait dock; }
dock_ctl_start() { start_instance dock; }
dock_restart() { cmd_restart dock; }
for c in dock_start dock_ctl_start dock_restart; do
    if ! KEEP_MARKER=1 run "$c" && ! grep -q "compose dock up" "$calls" && grep -q "delete ${DOCK_MARKER}" "${tmp}/said"; then
        ok "Docker's own marker refuses a start (${c})"
    else
        bad "Docker's own marker did not refuse ${c}: $(did)"
    fi
done
rm -f "${OPENALGO_CONF_DIR}/offline"
dock_then_link() { SETUP_LINK=1; issue_setup_link_early docker dock "$OPENALGO_TEST_DOMAIN"; start_and_wait dock; }
if KEEP_MARKER=1 run dock_then_link && [ ! -e "$DOCK_MARKER" ] && grep -qx "compose dock up -d" "$calls"; then
    ok "Docker: a made setup link lifts the instance's own marker, and then it starts"
else
    bad "Docker, a made setup link, did: $(did); marker left: $([ -e "$DOCK_MARKER" ] && echo yes || echo no)"
fi

# The marker keeps every start refusing until a run makes the link.
mkdir -p "${MARKER%/*}" && : > "$MARKER"
start_while_offline() { start_instance main; }
if ! KEEP_MARKER=1 run start_while_offline && ! grep -q "enable\|start" "$calls" \
    && grep -q "was taken offline" "${tmp}/said"; then
    ok "an instance taken offline is not started (openalgo-ctl, update.sh)"
else
    bad "An instance taken offline was started: $(did)"
fi
installer_while_offline() { SETUP_LINK=0; start_and_wait main; }
if ! KEEP_MARKER=1 run installer_while_offline && ! grep -qx "$START" "$calls"; then
    ok "a rerun without the options that took it offline does not start it either"
else
    bad "A rerun without --setup-link started the instance taken offline: $(did)"
fi
link_then_start() { SETUP_LINK=1; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if KEEP_MARKER=1 run link_then_start && grep -qx "$START" "$calls" && [ ! -e "$MARKER" ]; then
    ok "a rerun that makes the link brings it back online"
else
    bad "A rerun that made the link did: $(did); marker left: $([ -e "$MARKER" ] && echo yes || echo no)"
fi

# --setup-link, the link cannot be made at the end on a running instance
# that does not ask for one.
late_fails() { SETUP_LINK=1 LINK=fail RUNNING=1; print_account_step main "$OPENALGO_TEST_DOMAIN"; }
if ! run late_fails && grep -qx "$OFFLINE" "$calls" && grep -q "left stopped" "${tmp}/said" && [ -e "$MARKER" ]; then
    ok "no link at the end: the instance is taken offline and the install stops"
else
    bad "A link that could not be made at the end did: $(did); said: $(cat "${tmp}/said")"
fi

# A scripted account that fails: never the open form.
ADMIN_USER=trader ADMIN_EMAIL=trader@example.com ADMIN_PASSWORD='Ci-Password-1!'
scripted_fails() { SETUP_LINK=0 SETUP=fail RUNNING=1; print_account_step main "$OPENALGO_TEST_DOMAIN"; }
if ! run scripted_fails && grep -qx "$OFFLINE" "$calls" && ! grep -qx "$START" "$calls" \
    && grep -q "was not created" "${tmp}/said" && ! grep -q "anyone who opens the site" "${tmp}/said"; then
    ok "a scripted account that fails takes the instance offline and the install stops"
else
    bad "A scripted account that failed did: $(did); said: $(cat "${tmp}/said")"
fi
scripted_fails_first() { SETUP=fail; scripted_account native main; start_and_wait main; }
if ! run scripted_fails_first && grep -qx "$OFFLINE" "$calls" && ! grep -qx "$START" "$calls"; then
    ok "a scripted account that fails before the first start stops the install before it"
else
    bad "A scripted account that failed before the first start did: $(did)"
fi

# A rerun with --admin-user: the account before anything starts the
# instance; a running one is stopped first unless it says it has its
# account.
rerun_scripted() { SETUP_LINK=0; create_native_instance main "$OPENALGO_TEST_DOMAIN"; start_and_wait main; }
if run rerun_scripted && [ "$(did)" = "server setup ${START} " ]; then
    ok "a rerun with --admin-user creates the account before the instance starts"
else
    bad "A rerun with --admin-user did: $(did)"
fi
rerun_scripted_running() { RUNNING=1; rerun_scripted; }
if run rerun_scripted_running && [ "$(first2)" = "${STOP} server setup " ]; then
    ok "a running instance still waiting for its account is stopped before the account is created"
else
    bad "A rerun with --admin-user on a running instance did: $(did)"
fi
rerun_scripted_silent() { RUNNING=1 CHECK=none; rerun_scripted; }
if run rerun_scripted_silent && [ "$(first2)" = "${STOP} server setup " ]; then
    ok "a running instance that does not answer the setup check is treated as waiting for its account"
else
    bad "A rerun with --admin-user on an instance that did not answer did: $(did)"
fi
rerun_scripted_done() { RUNNING=1 NEEDS=0; rerun_scripted; }
if run rerun_scripted_done && ! grep -q "stop\|server setup" "$calls"; then
    ok "a running instance that says it has its account is left alone"
else
    bad "A rerun with --admin-user on an instance with its account did: $(did)"
fi
rerun_scripted_exists() { SETUP=exists; scripted_account native main; echo "still running the install"; }
if run rerun_scripted_exists && grep -q "still running the install" "${tmp}/said"; then
    ok "an account already there counts as done"
else
    bad "An account already there stopped the install: $(cat "${tmp}/said")"
fi

# A stop that fails, under set -e: still checked, and said loudly.
cannot_stop() { RUNNING=1 SETUP=fail SYSTEMCTL_RC=1; scripted_account native main; }
if ! run cannot_stop && grep -q "WARNING: main could not be stopped.*https://${OPENALGO_TEST_DOMAIN}/setup can create" "${tmp}/said" && [ -e "$MARKER" ]; then
    ok "an instance that could not be stopped is reported loudly"
else
    bad "An instance that could not be stopped was not reported: $(cat "${tmp}/said")"
fi
cannot_stop_before_setup() { RUNNING=1 SYSTEMCTL_RC=1; rerun_scripted; }
if ! run cannot_stop_before_setup && ! grep -q "server setup" "$calls" \
    && grep -q "could not be stopped to create its OpenAlgo account" "${tmp}/said"; then
    ok "an instance that cannot be stopped for its account stops the install"
else
    bad "An instance that could not be stopped for its account did: $(did); said: $(cat "${tmp}/said")"
fi
grep -qF "Ci-Password-1!" "${tmp}/said" && bad "The password was printed."

exit "$fail"
