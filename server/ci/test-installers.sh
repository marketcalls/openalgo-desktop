#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the installers and openalgo-ctl from
# their first line to their last, as an operator runs them, with everything
# that touches the host stubbed (apt, nginx, systemd, Docker, the server's
# own commands). Each case runs the real script in a new bash, so set -e,
# set -u and the traps behave as on a server; ${tmp}/calls says what it did,
# in order, and ${tmp}/said what it printed.
#
#   server/ci/test-installers.sh

# The stubs are called by the scripts under test, which also expand CASE.
# shellcheck disable=SC2329,SC2016
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
install_dir="$(cd "${here}/../install" && pwd)"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
bad() { echo "::error::$1"; echo "  did: $(did)"; sed 's/^/  said: /' "${tmp}/said"; fail=1; }
ok() { echo "ok: $1"; }

# The scripts under test, beside a lib/common.sh that is the real one (at
# ${tmp}/library) with the stubs after it.
mkdir -p "${tmp}/run/lib"
cp "$install_dir"/*.sh "$install_dir/openalgo-ctl" "${tmp}/run/"
echo "${install_dir}/lib/common.sh" > "${tmp}/library"
api=$(grep -x 'OPENALGO_COMMON_API=[0-9]*' "${install_dir}/lib/common.sh")
printf '. "$(cat "${T}/library")"\n%s\n. "${T}/stubs"\neval "${CASE:-}"\n' "$api" > "${tmp}/run/lib/common.sh"

cat > "${tmp}/stubs" <<'STUBS'
OPENALGO_CONF_DIR="${T}/etc" OPENALGO_PROXY_DIR="${T}/etc/proxy" OPENALGO_DATA_ROOT="${T}/data"
OPENALGO_TOOLS="${T}/tools" OPENALGO_TOOLS_CTL="${T}/openalgo-ctl"
OPENALGO_DOCKER_ROOT="${T}/opt" OPENALGO_BACKUP_ROOT="${T}/backups" NGINX_AVAILABLE="${T}/sites"
call() { echo "$*" >> "${T}/calls"; }
# The host's own commands and settings: recorded, not done.
require_root() { :; }
init_log() { LOG_FILE="${T}/log"; }
detect_os() { OS_ID=ubuntu OS_VERSION=24.04; }
detect_arch() { ARCH=amd64; }
for step in setup_timezone setup_swap install_host_packages ensure_package install_cosign \
    setup_firewall open_web_ports harden_host offer_root_keys_only ensure_proxy_secret; do
    eval "${step}() { call ${step}; }"
done
setup_nginx_common() { check_web_ports; call setup_nginx_common; }
setup_site() { call "setup_site ${INSTANCE} ${DOMAIN} ${EMAIL}"; [ "${CERTIFICATE:-ok}" = ok ] || die "Let's Encrypt did not issue a certificate for ${DOMAIN}."; }
apt_install() { call "apt_install $*"; }
put_host_file() { cat > /dev/null; call "put_host_file $1"; }
fail2ban-client() { return 0; }
# Without the owner and group, which need root.
install() {
    local args=()
    while [ $# -gt 0 ]; do
        case "$1" in -o | -g) shift 2 ;; *) args+=("$1"); shift ;; esac
    done
    command install "${args[@]}"
}
port_listening() { return 1; }
wait_for_app() { return 0; }
check_setup() { echo '{"needs_setup": true}'; }
pull_image() { echo "ghcr.io/marketcalls/openalgo-server:$1@sha256:0"; }
latest_version() { echo 1.0.14; }
# The release's package, unpacked.
release_files() { echo "${T}/release"; }
# Port 80 or 443 held by BUSY.
ss() { [ -z "${BUSY:-}" ] || echo "LISTEN 0 511 *:80 *:* users:((\"${BUSY}\",pid=9,fd=4))"; }
# An instance runs while ${T}/running/<instance> is there.
systemctl() {
    local unit="${*: -1}"
    unit="${unit#openalgo@}"
    case "$1" in
        is-active) [ -e "${T}/running/${unit}" ]; return ;;
        is-enabled) echo enabled; return ;;
        start | enable) call "start ${unit}"; : > "${T}/running/${unit}" ;;
        stop) call "stop ${unit}"; rm -f "${T}/running/${unit}" ;;
        *) call "systemctl $*" ;;
    esac
}
compose() {
    local instance="$1"
    shift
    case "$1" in
        ps) [ ! -e "${T}/running/${instance}" ] || echo container ;;
        up) call "start ${instance}"; : > "${T}/running/${instance}" ;;
        stop) call "stop ${instance}"; rm -f "${T}/running/${instance}" ;;
    esac
}
docker() { case "$*" in *Health.Status*) echo healthy ;; esac; }
run_server_command() {
    call "server $2 ${*:3}"
    [ "${3} ${4:-}" != "${SERVER_FAILS:-}" ]
}
STUBS

# run <script> [arguments]: one run; settings for the stubs come from the
# environment, and CASE is evaluated after them.
run() {
    local script="$1" rc=0
    shift
    : > "${tmp}/calls"
    T="$tmp" bash "${tmp}/run/${script}" "$@" > "${tmp}/said" 2>&1 < "${STDIN:-/dev/null}" || rc=$?
    return "$rc"
}
did() { tr '\n' ';' < "${tmp}/calls"; }
said() { grep -qF -- "$1" "${tmp}/said"; }
called() { grep -qxF -- "$1" "${tmp}/calls"; }
# A server with nothing on it.
fresh() {
    rm -rf "${tmp:?}"/{etc,data,opt,backups,sites,running,tools,openalgo-ctl}
    mkdir -p "${tmp}"/{etc,data,opt,backups,sites,running}
}

# ---- fail2ban answered yes under sudo, which passes neither SSH_CLIENT nor
# SSH_CONNECTION on, with no login record either.
unset SSH_CLIENT SSH_CONNECTION
fail2ban='ANSWER_FAIL2BAN=y; who() { return 1; }; signin_jail_wanted() { return 1; }'
fresh
if CASE="$fail2ban" run install.sh --yes --domain algo.example.com \
    && called "start main" && called "put_host_file /etc/fail2ban/jail.d/openalgo.conf" \
    && said "Your SSH address could not be found" && said "Open https://algo.example.com/ now"; then
    ok "fail2ban without an SSH address, then OpenAlgo is started"
else
    bad "install.sh with fail2ban and no SSH_CLIENT did not finish."
fi
# The address when there is one: SSH's own variables, else the login record.
address='ssh_client_address; echo; exit'
if CASE="$address" SSH_CLIENT="203.0.113.7 50000 22" run install.sh && said 203.0.113.7 \
    && CASE="$address" SSH_CONNECTION="2001:db8::7 50000 2001:db8::1 22" run install.sh && said 2001:db8::7 \
    && CASE="who() { echo 'trader pts/0 2026-12-22 09:00 (198.51.100.4)'; }; ${address}" run install.sh && said 198.51.100.4; then
    ok "the SSH address from SSH_CLIENT, SSH_CONNECTION or the login record"
else
    bad "ssh_client_address did not find the SSH address."
fi
if CASE="who() { return 1; }; ssh_client_address; echo went on; exit" run install.sh && said "went on"; then
    ok "no SSH address and no login record is not an error"
else
    bad "ssh_client_address failed without an SSH address."
fi
# The same on a terminal, every question asked and answered (on-terminal.py,
# which smoke-native.sh uses for a real install).
printf '%s\t%s\n' "time zone" y "one-time setup link" n "Set up fail2ban" y "Also ban addresses" n "root can sign in" n \
    > "${tmp}/answers"
fresh
if CASE='timedatectl() { echo UTC; }; signin_jail_wanted() { answered_or_ask "$ANSWER_SIGNIN_JAIL" "$SIGNIN_JAIL_QUESTION" n; }' \
    T="$tmp" python3 "${here}/on-terminal.py" "${tmp}/answers" -- bash "${tmp}/run/install.sh" --domain algo.example.com --no-tls \
    > "${tmp}/said" 2>&1 && called "put_host_file /etc/fail2ban/jail.d/openalgo.conf" && called "start main" \
    && ! called "put_host_file /etc/fail2ban/filter.d/openalgo-signin.conf" && said "Open https://algo.example.com/ now"; then
    ok "install.sh on a terminal, with yes to fail2ban"
else
    bad "install.sh on a terminal with yes to fail2ban did not finish."
fi

# ---- install-docker.sh downloaded on its own: every run after the first
# works from the common.sh the first one installed.
repo="$(cd "${here}/../.." && pwd)"
package="${tmp}/release/usr/share/openalgo-server"
mkdir -p "${package}/lib" "${tmp}/release/usr/bin" "${tmp}/downloaded/a/b"
cp "${install_dir}/lib/common.sh" "${package}/lib/"
cp "${install_dir}/lib/common.sh" "${tmp}/downloaded/a/b/common.sh"
cp -R "${repo}/server/nginx" "${repo}/docker-compose.yaml" "$package/"
cp "${install_dir}/openalgo-ctl" "${tmp}/release/usr/bin/"
fresh
echo "${tmp}/downloaded/a/b/common.sh" > "${tmp}/library"
if ! CERTIFICATE=refused run install-docker.sh --yes --domain algo.example.com \
    && said "Let's Encrypt did not issue a certificate" && [ -x "${tmp}/openalgo-ctl" ]; then
    ok "a first Docker install stopped by its certificate"
else
    bad "install-docker.sh did not stop at the refused certificate."
fi
echo "${tmp}/tools/lib/common.sh" > "${tmp}/library"
echo "# the next version's" >> "${package}/nginx/openalgo-http.conf"
if run install-docker.sh --yes --domain algo.example.com && called "start algo-example-com" \
    && said "Open https://algo.example.com/ now" \
    && cmp -s "${package}/nginx/openalgo-http.conf" "${tmp}/tools/nginx/openalgo-http.conf"; then
    ok "the same command again carries on, with this version's files"
else
    bad "A second run of install-docker.sh did not carry on."
fi
if run install-docker.sh --yes --domain second.example.com && called "start second-example-com" \
    && grep -q '"127.0.0.1:5001:5000"' "${tmp}/opt/second-example-com/docker-compose.yaml"; then
    ok "a run for a second domain"
else
    bad "install-docker.sh did not set up a second domain."
fi
echo "${install_dir}/lib/common.sh" > "${tmp}/library"

exit "$fail"
