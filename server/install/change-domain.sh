#!/usr/bin/env bash
# OpenAlgo server: move an instance to a new domain (docs/server-build.md, W9).
#
#   sudo ./change-domain.sh <instance> --domain new.example.com
#
# Gets a certificate for the new domain first (nothing changes if that
# fails), keeps a copy of the old nginx site, writes the site for the new
# domain, sets the instance's server and feed addresses, and restarts it.
# Like update.sh it runs only between 00:30 and 08:00 IST unless --force:
# after the restart OpenAlgo waits for you to sign in.
# Afterwards change the redirect URL in your broker's developer console to
# https://<new domain>/<broker>/callback, and the base URL in your SDK
# scripts, TradingView alerts and other clients.
#
# Options: --domain <name>, --email <address>, --yes, --force; --no-tls for tests.

set -euo pipefail

# lib/common.sh beside this script, installed by the package, or downloaded.
common_sh() {
    local here f
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    for f in "${here}/lib/common.sh" /usr/share/openalgo-server/lib/common.sh \
        /usr/local/share/openalgo-server/lib/common.sh; do
        # Not from a folder others can write to (the script run from /tmp):
        # a planted lib/common.sh would run as root.
        # An installed copy older than this script (without
        # OPENALGO_COMMON_API=5) lacks what it calls.
        [ -f "$f" ] && [ -z "$(find "$(dirname "$f")" "$(dirname "$(dirname "$f")")" -maxdepth 0 -perm -o+w 2>/dev/null)" ] \
            && grep -qx 'OPENALGO_COMMON_API=5' "$f" && { echo "$f"; return 0; }
    done
    # Fetched from the same branch as this script, so the two match; the
    # files it then needs come from the release's signed package.
    f=$(mktemp)
    curl -fsSL -m 60 --retry 3 -o "$f" \
        https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/lib/common.sh \
        || { echo "Could not download the installer's shared file (lib/common.sh)." >&2; exit 1; }
    echo "$f"
}
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$(common_sh)"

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
OLD_DOMAIN=$(instance_domain "$INSTANCE")
read_domain "$DOMAIN_ARG"
[ "$DOMAIN" != "$OLD_DOMAIN" ] || die "${INSTANCE} already serves ${DOMAIN}."
check_domain_free "$DOMAIN" "$INSTANCE"
read_email "$EMAIL" "$DOMAIN" "$NO_TLS"
ask_yes_no "Move ${INSTANCE} from ${OLD_DOMAIN} to ${DOMAIN}? It restarts, and you sign in again." y || exit 0

site="${NGINX_AVAILABLE}/openalgo-${INSTANCE}"
if [ -f "$site" ]; then
    cp -p "$site" "${site}.${OLD_DOMAIN}.bak"
    log_message "The old site is kept as ${site}.${OLD_DOMAIN}.bak" "$GREEN"
fi
open_web_ports
setup_site "$EMAIL" "$NO_TLS"
trap start_stopped EXIT
if instance_running "$INSTANCE"; then stop_for_now "$INSTANCE"; fi
set_domain "$KIND" "$INSTANCE" "$DOMAIN"
start_and_wait "$INSTANCE"
print_summary "$INSTANCE" "$DOMAIN"
log_message "Change the redirect URL in your broker's developer console to https://${DOMAIN}/<broker>/callback, and the address in your SDK scripts and alerts." "$YELLOW"
