# shellcheck shell=bash
# The stubbed host of the installers' tests (test-installers.sh,
# test-change-domain.sh). Sourced, never run. The installers and
# openalgo-ctl run from their first line to their last, as an operator runs
# them, with everything that touches the host stubbed (apt, nginx, systemd,
# Docker, the server's own commands). Each case runs the real script in a
# new bash, so set -e, set -u and the traps behave as on a server;
# ${tmp}/calls says what it did, in order, and ${tmp}/said what it printed.

# The stubs are called by the scripts under test, which also expand CASE.
# shellcheck disable=SC2329,SC2016,SC2034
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
OPENALGO_TOOLS="${T}/tools" OPENALGO_TOOLS_CTL="${T}/openalgo-ctl" OPENALGO_PACKAGE_CTL="${T}/package-ctl"
OPENALGO_PACKAGE_CACHE="${T}/cache" NGINX_ETC="${T}/nginx" OPENALGO_HOSTS_FILE="${T}/hosts"
OPENALGO_DOCKER_ROOT="${T}/opt" OPENALGO_BACKUP_ROOT="${T}/backups" NGINX_AVAILABLE="${T}/sites" NGINX_ENABLED="${T}/enabled"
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
if [ -z "${REAL_SITES:-}" ]; then
    nginx() { call nginx; }
    install_nginx_shared() { call install_nginx_shared; }
    upgrade_site() { call upgrade_site; }
    setup_site() { call "setup_site ${INSTANCE} ${DOMAIN} ${EMAIL}"; [ "${CERTIFICATE:-ok}" = ok ] || die "Let's Encrypt did not issue a certificate for ${DOMAIN}."; }
else
    # The library's own site functions. nginx refuses a site file named
    # NGINX_REFUSES that is for new.example.com, and everything while
    # ${T}/broken is there; it serves what it last loaded (systemctl
    # reload): ${T}/live.
    nginx() {
        case "$1" in
            -v) echo "nginx version: nginx/1.24.0" >&2 ;;
            -t) [ ! -e "${T}/broken" ] || return 1; [ -z "${NGINX_REFUSES:-}" ] || ! grep -q "server_name new.example.com;" "${T}/enabled/${NGINX_REFUSES}" ;;
        esac
    }
    certbot() { call certbot; [ "${CERTIFICATE:-ok}" = ok ]; }
fi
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
# The domain whose DNS answers with Cloudflare's proxy: PROXIED.
domain_behind_cloudflare() { [ "$1" = "${PROXIED:-}" ]; }
# DNS answers for every name, unless NO_DNS is set.
getent() { [ -z "${NO_DNS:-}" ] && echo "203.0.113.7 STREAM ${*: -1}"; }
wait_for_app() { return 0; }
check_setup() { echo '{"needs_setup": true}'; }
pull_image() { echo "ghcr.io/marketcalls/openalgo-server:$1@sha256:0"; }
latest_version() { echo 1.0.14; }
# The release's package, unpacked.
release_files() { echo "${T}/release"; }
# Port 80 or 443 held by BUSY.
ss() { [ -z "${BUSY:-}" ] || echo "LISTEN 0 511 *:80 *:* users:((\"${BUSY}\",pid=9,fd=4))"; }
# An instance runs while ${T}/running/<instance> is there. (No bare `return`
# in what an EXIT trap calls: there it means the status before the trap.)
systemctl() {
    local unit="${*: -1}"
    unit="${unit#openalgo@}"
    case "$1" in
        is-active) [ -e "${T}/running/${unit}" ] ;;
        is-enabled) echo enabled ;;
        start | enable) call "start ${unit}"; : > "${T}/running/${unit}" ;;
        stop) call "stop ${unit}"; rm -f "${T}/running/${unit}" ;;
        reload) call "reload ${unit}"; rm -rf "${T}/live"; cp -RL "${T}/enabled" "${T}/live" ;;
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
# SERVER_FAILS: the command that fails. The addresses are kept as the app
# keeps them (${T}/app/<instance>), and only a stopped instance takes them.
run_server_command() {
    call "server $2 ${*:3}"
    # shellcheck disable=SC2053 # a pattern
    [[ -z "${SERVER_FAILS:-}" || "${*:3}" != ${SERVER_FAILS} ]] || return 1
    if [ "${3} ${4:-}" = "config set" ]; then
        [ ! -e "${T}/running/$2" ] || return 1
        mkdir -p "${T}/app/$2"
        echo "$6" > "${T}/app/$2/$5"
    elif [ "${3} ${4:-}" = "config show" ]; then
        printf 'host_server   %s\nwebsocket_url %s\n' "$(cat "${T}/app/$2/host_server")" "$(cat "${T}/app/$2/websocket_url")"
    fi
}
STUBS

# run <script> [arguments]: one run; settings for the stubs come from the
# environment, and CASE is evaluated after them.
run() {
    local script="$1" rc=0
    shift
    : > "${tmp}/calls"
    { T="$tmp" bash "${tmp}/run/${script}" "$@" > "${tmp}/said" 2>&1 < "${STDIN:-/dev/null}" || rc=$?; } 2>/dev/null
    return "$rc"
}
did() { tr '\n' ';' < "${tmp}/calls"; }
said() { grep -qF -- "$1" "${tmp}/said"; }
called() { grep -qxF -- "$1" "${tmp}/calls"; }
# The release's package, unpacked, at ${tmp}/release (release_files), and
# the shared file as a run of a downloaded script has it, with no checkout
# beside it.
downloaded() {
    local package="${tmp}/release/usr/share/openalgo-server" repo="${install_dir}/../.."
    rm -rf "${tmp:?}/release"
    mkdir -p "${package}/lib" "${tmp}/release/usr/bin" "${tmp}/downloaded/a/b"
    cp "${install_dir}/lib/common.sh" "${package}/lib/"
    cp "${install_dir}/lib/common.sh" "${tmp}/downloaded/a/b/common.sh"
    cp -R "${repo}/server/nginx" "${repo}/docker-compose.yaml" "$package/"
    cp "${install_dir}/openalgo-ctl" "${tmp}/release/usr/bin/"
    echo "${tmp}/downloaded/a/b/common.sh" > "${tmp}/library"
}
# A server with nothing on it.
fresh() {
    rm -rf "${tmp:?}"/{etc,data,opt,backups,sites,enabled,live,app,running,tools,openalgo-ctl,broken,package-ctl,cache,nginx,docker,hosts}
    mkdir -p "${tmp}"/{etc,data,opt,backups,sites,enabled,running}
}
# The same with one native instance, main, running on algo.example.com.
existing() {
    fresh
    printf 'HTTP_PORT=5000\nWS_PORT=8765\n' > "${tmp}/etc/main.conf"
    echo algo.example.com > "${tmp}/etc/main.domain"
    mkdir "${tmp}/data/main"
    : > "${tmp}/running/main"
}
