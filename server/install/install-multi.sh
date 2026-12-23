#!/usr/bin/env bash
# OpenAlgo server: several traders on one Ubuntu or Debian server, each with
# their own instance, domain, certificate, data and login
# (docs/server-build.md, W9).
#
#   sudo ./install-multi.sh
#
# Asks how many instances and a name and domain for each. Instance <name>
# runs as service openalgo@<name> with its data in /var/lib/openalgo/<name>
# and the next free ports from 5000 and 8765. Instances are reached by their
# own domain only, never by port, so their sign-in cookies never meet. The
# server itself is set up as by install.sh (firewall, security updates,
# kernel settings, fail2ban when asked). Every question is asked at the
# start. Each trader then creates their account on their site's setup form,
# https://<domain>/setup, as on OpenAlgo web (two-factor sign-in off until they turn it on on
# Profile); until they do, whoever opens that site first can. With
# --setup-link (or yes to its question) each new instance takes the form only
# with a one-time setup link, printed at the end (a new link: sudo
# openalgo-ctl setup-link <name>).
#
# Options for unattended runs:
#   --site <name>=<domain>   an instance (repeat for each)
#   --email <address>        the Let's Encrypt account's address (as install.sh)
#   --version <x.y.z>, --yes, --deb <file>, --no-tls, --skip-verify, --setup-link
#                            as install.sh
#   --admin-user, --admin-email, --admin-password-file, --admin-password-stdin
#                            as install.sh: the same account in every new instance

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
common=$(common_sh install-multi.sh "$@")
case "$common" in */common.sh) ;; *) exec bash "$common" "$@" ;; esac
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$common"

SITES=() EMAIL_ARG="" VERSION="" DEB="" NO_TLS=0
while [ $# -gt 0 ]; do
    case "$1" in
        --site) SITES+=("${2:?--site needs <name>=<domain>}"); shift 2 ;;
        --email) EMAIL_ARG="${2:?--email needs a value}"; shift 2 ;;
        --version) VERSION="${2:?--version needs a value}"; VERSION="${VERSION#v}"; shift 2 ;;
        --deb) DEB="$(readlink -f "${2:?--deb needs a file}")"; shift 2 ;;
        --yes) ASSUME_YES=1; shift ;;
        --no-tls) NO_TLS=1; shift ;;
        --skip-verify) SKIP_VERIFY=1; shift ;;
        --admin-user) ADMIN_USER="${2:?--admin-user needs a value}"; shift 2 ;;
        --admin-email) ADMIN_EMAIL="${2:?--admin-email needs a value}"; shift 2 ;;
        --admin-password-file) ADMIN_PASSWORD_FILE="${2:?--admin-password-file needs a file}"; shift 2 ;;
        --admin-password-stdin) ADMIN_PASSWORD_STDIN=1; shift ;;
        --setup-link) SETUP_LINK=1; shift ;;
        -h | --help) sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown option $1 (see --help)." >&2; exit 2 ;;
    esac
done

require_root
init_log install-multi
note_skip_verify
detect_os native
detect_arch
check_web_ports
read_admin_account

# Asked when no --site was given.
ask_sites() {
    local count i name
    read -r -p "How many OpenAlgo instances? " count || count=""
    [[ "$count" =~ ^[1-9][0-9]?$ ]] || die "Give a number from 1 to 99."
    for ((i = 1; i <= count; i++)); do
        read -r -p "Instance ${i}: a short name (letters, digits, dashes, for example trader${i}): " name || name=""
        valid_instance_name "$name" || die "\"${name}\" is not a usable name: lowercase letters, digits and dashes."
        read_domain ""
        SITES+=("${name}=${DOMAIN}")
    done
}

if [ ${#SITES[@]} -eq 0 ]; then
    [ -t 0 ] || die "Give each instance with --site <name>=<domain>."
    ask_sites
fi
for n in "${!SITES[@]}"; do
    site="${SITES[$n]}"
    valid_instance_name "${site%%=*}" || die "\"${site%%=*}\" is not a usable instance name: lowercase letters, digits and dashes."
    DOMAIN="${site#*=}"
    validate_domain "$DOMAIN" || die "\"${DOMAIN}\" is not a domain name."
    SITES[n]="${site%%=*}=${DOMAIN,,}"
done
# One address for them all: a server has one Let's Encrypt account.
read_email "$EMAIL_ARG" "${SITES[0]#*=}" "$NO_TLS"
ask_host_questions

setup_timezone
setup_swap
install_host_packages
ensure_package "$DEB" "$VERSION"
setup_nginx_common
setup_firewall
for site in "${SITES[@]}"; do
    INSTANCE="${site%%=*}"
    DOMAIN="${site#*=}"
    log_message "\n=== ${INSTANCE}: ${DOMAIN} ===" "$BLUE"
    create_native_instance "$INSTANCE" "$DOMAIN"
    setup_site "$EMAIL" "$NO_TLS"
done
harden_host
setup_fail2ban
offer_root_keys_only
for site in "${SITES[@]}"; do
    start_and_wait "${site%%=*}"
done
report_changes
for site in "${SITES[@]}"; do
    print_summary "${site%%=*}" "${site#*=}"
done
print_host_summary
for site in "${SITES[@]}"; do
    print_account_step "${site%%=*}" "${site#*=}"
done
scrub_password
