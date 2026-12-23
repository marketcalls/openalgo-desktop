#!/usr/bin/env bash
# OpenAlgo server: move an instance to a new domain (docs/server-build.md, W9).
#
#   sudo ./change-domain.sh <instance> --domain new.example.com
#
# Gets a certificate for the new domain first (nothing changes if that
# fails), keeps a copy of the old nginx site, stops the instance, sets its
# server and feed addresses, writes the site for the new domain and starts it
# again. A step that fails, Ctrl+C or a lost SSH session puts the old domain
# back: its addresses, its site, and the instance running as before; what
# could not be put back is named. A move cut short by a power failure is
# finished by the same command, or undone by --domain with the old domain.
# Like update.sh it runs only between 00:30 and 08:00 IST unless --force:
# after the restart OpenAlgo waits for you to sign in.
# Afterwards change the redirect URL in your broker's developer console to
# https://<new domain>/<broker>/callback, and the base URL in your SDK
# scripts, TradingView alerts and other clients.
#
# Options: --domain <name>, --email <address>, --yes, --force; --no-tls for tests.

set -euo pipefail

# lib/common.sh beside this script, installed by the package, or downloaded.
# Prints its path, or that of a copy of this script to run in its place.
# <script> is this one's name; then its arguments.
common_sh() {
    local here f script="$1" version="" raw dir api
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    for f in "${here}/lib/common.sh" /usr/share/openalgo-server/lib/common.sh \
        /usr/local/share/openalgo-server/lib/common.sh; do
        # Not from a folder others can write to (the script run from /tmp):
        # a planted lib/common.sh would run as root.
        # An installed copy older than this script (without
        # OPENALGO_COMMON_API=6) lacks what it calls.
        [ -f "$f" ] && [ -z "$(find "$(dirname "$f")" "$(dirname "$(dirname "$f")")" -maxdepth 0 -perm -o+w 2>/dev/null)" ] \
            && grep -qx 'OPENALGO_COMMON_API=6' "$f" && { echo "$f"; return 0; }
    done
    # Downloaded from the release this run is about, by its tag, never from
    # master, which holds what is not released yet: the release --version
    # names, else the one of --deb's package, else the latest.
    while [ $# -gt 0 ]; do
        case "$1" in
            --version) version="${2:-}"; break ;;
            --deb) version=$(dpkg-deb -f "${2:-}" Version 2>/dev/null) || version="" ;;
        esac
        shift
    done
    [ -n "$version" ] || version=$(curl -fsSL -m 30 --retry 3 -o /dev/null -w '%{url_effective}' \
        https://github.com/marketcalls/openalgo-desktop/releases/latest) || version=""
    version="${version##*/}"
    version="${version#v}"
    [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] \
        || { echo "Could not tell which OpenAlgo release to use, so nothing was changed. Check this server's internet access, or name the release with --version." >&2; exit 1; }
    raw="https://raw.githubusercontent.com/marketcalls/openalgo-desktop/refs/tags/v${version}/server/install"
    # As in the source tree, in a folder only root can open: the shared file
    # looks for the files it needs beside itself first.
    dir="$(mktemp -d)/server/install"
    (umask 022 && mkdir -p "${dir}/lib")
    curl -fsSL -m 60 --retry 3 -o "${dir}/lib/common.sh" "${raw}/lib/common.sh" \
        || { echo "Could not download the installer's shared file of OpenAlgo ${version}, so nothing was changed. Check this server's internet access, and the version: the server's first release is 1.0.14." >&2; exit 1; }
    api=$(grep -x 'OPENALGO_COMMON_API=[0-9]*' "${dir}/lib/common.sh") || api=""
    [ "$api" != OPENALGO_COMMON_API=6 ] || { echo "${dir}/lib/common.sh"; return 0; }
    # This script is newer or older than that release and does not work with
    # its shared file: the release's own copy of the script does.
    if ! curl -fsSL -m 60 --retry 3 -o "${dir}/${script}" "${raw}/${script}" || [ -z "$api" ] || ! grep -qF "'${api}'" "${dir}/${script}"; then
        echo "Could not download a ${script} that works with OpenAlgo ${version}, so nothing was changed. Check this server's internet access and run it again." >&2
        exit 1
    fi
    echo "Using the ${script} of OpenAlgo ${version}." >&2
    echo "${dir}/${script}"
}
common=$(common_sh change-domain.sh "$@")
case "$common" in */common.sh) ;; *) exec bash "$common" "$@" ;; esac
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$common"

INSTANCE="" DOMAIN_ARG="" EMAIL="" NO_TLS=0 FORCE=0
while [ $# -gt 0 ]; do
    case "$1" in
        --domain) DOMAIN_ARG="${2:?--domain needs a value}"; shift 2 ;;
        --email) EMAIL="${2:?--email needs a value}"; shift 2 ;;
        --yes) ASSUME_YES=1; shift ;;
        --no-tls) NO_TLS=1; shift ;;
        --force) FORCE=1; shift ;;
        -h | --help) sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        -*) echo "Unknown option $1 (see --help)." >&2; exit 2 ;;
        *) INSTANCE="$1"; shift ;;
    esac
done

require_root
init_log change-domain
[ -n "$INSTANCE" ] || die "Name the instance: sudo ./change-domain.sh <instance> --domain <new domain> (see: sudo openalgo-ctl list)."
instance_name_ok "$INSTANCE" || die "\"${INSTANCE}\" is not an instance name (see: sudo openalgo-ctl list)."
KIND=$(instance_kind "$INSTANCE") || die "There is no instance called ${INSTANCE} (see: sudo openalgo-ctl list)."
refuse_market_hours "$FORCE" "A domain change"
if kept_offline "$INSTANCE"; then exit 1; fi
OLD_DOMAIN=$(instance_domain "$INSTANCE")
[ -n "$OLD_DOMAIN" ] || die "${INSTANCE} has no domain yet: its installation was cut short. Run the installer again with the domain you want."
DOMAIN_FILE=$(domain_file "$INSTANCE")
SITE="${NGINX_AVAILABLE}/openalgo-${INSTANCE}"

# Whether the nginx site <file> is <domain>'s.
site_serves() {
    [ -f "$1" ] && awk -v domain="$2" '
        $1 == "server_name" { sub(/;.*/, ""); for (i = 2; i <= NF; i++) if ($i == domain) found = 1 }
        END { exit !found }' "$1"
}

read_domain "$DOMAIN_ARG"
if [ -f "${DOMAIN_FILE}.moving" ]; then
    log_message "An earlier move of ${INSTANCE} from ${OLD_DOMAIN} to $(cat "${DOMAIN_FILE}.moving") did not finish; this run finishes a move to ${DOMAIN}." "$YELLOW"
elif [ "$DOMAIN" = "$OLD_DOMAIN" ] && site_serves "$SITE" "$DOMAIN"; then
    die "${INSTANCE} already serves ${DOMAIN}."
fi
check_domain_free "$DOMAIN" "$INSTANCE"
read_email "$EMAIL" "$DOMAIN" "$NO_TLS"
ask_yes_no "Move ${INSTANCE} from ${OLD_DOMAIN} to ${DOMAIN}? It restarts, and you sign in again." y || exit 0

# before: nothing of the old domain was touched; moving: it may have been;
# moved: the new domain is the instance's.
STAGE=before
WAS_RUNNING=0
# The copy the old domain's site is put back from.
OLD_SITE=""

# Keeps the old domain's site beside the new one. A copy already there is
# never written over (1.0.14's second run saved the new site over it), and
# where nginx was already moved it is the only one there is.
keep_old_site() {
    local kept="${SITE}.${OLD_DOMAIN}.bak"
    if site_serves "$SITE" "$OLD_DOMAIN"; then
        if [ -f "$kept" ] && ! cmp -s "$SITE" "$kept"; then
            kept="${SITE}.${OLD_DOMAIN}.$(date +%Y%m%d_%H%M%S).bak"
        fi
        { cp -p "$SITE" "${kept}.part" && mv "${kept}.part" "$kept"; } \
            || die "Could not keep a copy of the old site as ${kept} (is the disk full?)."
        log_message "The old site is kept as ${kept}" "$GREEN"
    elif ! site_serves "$kept" "$OLD_DOMAIN"; then
        return 0
    fi
    OLD_SITE="$kept"
}

put_old_site_back() {
    local touched=0
    [ -n "$OLD_SITE" ] || return 1
    if ! cmp -s "$OLD_SITE" "$SITE"; then
        touched=1
        cp -p "$OLD_SITE" "$SITE" || return 1
    fi
    nginx -t >> "$LOG_FILE" 2>&1 && { systemctl reload nginx || systemctl restart nginx; } && return 0
    # A site nginx refused was never loaded (install_nginx_file), so nginx
    # still serves the old one.
    [ "$touched" -eq 0 ]
}

# One of the app's addresses set to the old domain's, or never changed (a
# full disk refuses this write as it refused the one before).
put_address_back() {
    local said
    run_server_command "$KIND" "$INSTANCE" config set "$1" "$2" >> "$LOG_FILE" 2>&1 && return 0
    said=$(run_server_command "$KIND" "$INSTANCE" config show 2>> "$LOG_FILE") || return 1
    [ "$(awk -v key="$1" '$1 == key { print $2 }' <<< "$said")" = "$2" ]
}

# A message from the trap below, whatever became of the terminal.
tell() { log_message "$@" || true; }

# The old domain put back, however the run ended before the move was done
# (die, Ctrl+C, a lost SSH session). Every step is tried whatever became of
# the one before it, and nothing interrupts it.
put_back() {
    local left=()
    trap '' HUP INT TERM PIPE
    [ "$STAGE" != moved ] || return 0
    drop_challenge_site "$INSTANCE"
    if [ "$STAGE" = moving ]; then
        tell "\nThe move to ${DOMAIN} did not finish. Putting ${OLD_DOMAIN} back..." "$YELLOW"
        # Stopped whatever state it is in: one that keeps failing to start
        # would hold the settings now and then.
        stop_instance "$INSTANCE" >> "$LOG_FILE" 2>&1 || true
        put_address_back host_server "https://${OLD_DOMAIN}" || left+=("its server address")
        put_address_back websocket_url "wss://${OLD_DOMAIN}/ws" || left+=("its feed address")
        put_old_site_back || left+=("its nginx site (${SITE})")
    fi
    if [ "$WAS_RUNNING" -eq 1 ] && ! instance_running "$INSTANCE"; then
        [ "$KIND" != native ] || systemctl reset-failed "openalgo@${INSTANCE}" 2> /dev/null || true
        if ! start_instance "$INSTANCE" >> "$LOG_FILE" 2>&1 || ! wait_for_app "$(instance_http_port "$INSTANCE")"; then
            left+=("OpenAlgo itself, which does not answer (see: sudo openalgo-ctl logs ${INSTANCE})")
        fi
    fi
    if [ "${#left[@]}" -gt 0 ]; then
        tell "Not everything could be put back, so ${INSTANCE} may answer on neither domain:$(printf '\n  - %s' "${left[@]}")\nOnce the cause above is fixed, run this again with --domain ${DOMAIN} to finish the move, or with --domain ${OLD_DOMAIN} to go back. The log: ${LOG_FILE}" "$RED"
        return 0
    fi
    if [ "$STAGE" = before ] && [ -f "${DOMAIN_FILE}.moving" ]; then
        tell "This run changed nothing; the earlier move of ${INSTANCE} is still unfinished. Fix the cause above and run the same command again." "$YELLOW"
        return 0
    fi
    rm -f "${DOMAIN_FILE}.moving" || true
    if [ "$WAS_RUNNING" -eq 1 ] && [ "$STAGE" = moving ]; then
        tell "${INSTANCE} serves ${OLD_DOMAIN} as before; sign in again. Fix the cause above and run the same command to try again." "$YELLOW"
    else
        tell "Nothing was moved: ${INSTANCE} is on ${OLD_DOMAIN} as before." "$YELLOW"
    fi
}
nginx -t >> "$LOG_FILE" 2>&1 || die "nginx refuses its settings as they are now, before this change (see: sudo nginx -t). Fix that first; nothing was changed."
trap put_back EXIT

open_web_ports
prepare_site "$EMAIL" "$NO_TLS"
keep_old_site
if instance_running "$INSTANCE"; then
    WAS_RUNNING=1
    stop_instance "$INSTANCE" || die "${INSTANCE} could not be stopped (see: sudo openalgo-ctl logs ${INSTANCE})."
fi
STAGE=moving
printf '%s\n' "$DOMAIN" > "${DOMAIN_FILE}.moving" || die "Could not write ${DOMAIN_FILE}.moving (is the disk full?)."
configure_public_address "$KIND" "$INSTANCE" "$DOMAIN"
write_site openalgo.conf.template || true
start_and_wait "$INSTANCE"
mv "${DOMAIN_FILE}.moving" "$DOMAIN_FILE" || die "Could not save the new domain in ${DOMAIN_FILE}."
STAGE=moved
print_summary "$INSTANCE" "$DOMAIN"
log_message "Change the redirect URL in your broker's developer console to https://${DOMAIN}/<broker>/callback, and the address in your SDK scripts and alerts." "$YELLOW"
