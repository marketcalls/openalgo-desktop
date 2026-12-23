#!/usr/bin/env bash
# OpenAlgo server: install on Ubuntu 22.04 or newer, Debian 12 or newer
# (tested on 22.04 and 24.04, 12 and 13), x64 or ARM64 (docs/server-build.md,
# W9).
#
#   wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install.sh
#   chmod +x install.sh
#   sudo ./install.sh
#
# Asks for the domain, the email address for Let's Encrypt, whether to
# switch the server to IST and whether to turn on fail2ban for SSH and
# OpenAlgo's sign-in; then installs the openalgo-server package from
# the GitHub release (refused unless the pinned cosign verifies the release
# workflow's signature), sets up instance "main" behind
# nginx with a Let's Encrypt certificate, closes every port but SSH, HTTP and
# HTTPS, turns on automatic security updates (no automatic reboot), hardens
# the kernel's network settings and caps the journal. SSH settings are not
# changed; when root may sign in with a password and has a key, it offers
# (default no) to make root key-only. Every question is asked at the start;
# then it runs on its own. Your OpenAlgo account is created as on OpenAlgo
# web: open https://<domain>/setup as soon as it ends and fill in the form
# (two-factor sign-in off; turn it on later on Profile). Until you do,
# whoever opens the site first can create the account. To prevent that,
# answer yes to the setup-link question (default no) or give --setup-link:
# the site then takes the form only with a one-time link,
# https://<domain>/setup#<token>, printed at the end (lost it? sudo
# openalgo-ctl setup-link, which also turns the link on later). Running it
# again changes nothing and says so.
#
# Options for unattended runs:
#   --domain <name>    the domain (its DNS must point at this server)
#   --email <address>  the Let's Encrypt account's address for notices about
#                      the certificate (asked on a terminal; else admin@<domain>)
#   --version <x.y.z>  a release other than the latest
#   --yes              take every default without asking
#   --deb <file>       install this package file instead of downloading one
#                      (its signature <file>.sigstore.json from the release beside it)
#   --no-tls           a self-signed certificate instead of Let's Encrypt (tests)
#   --skip-verify      do not check the package's signature (warns, and the
#                      install log records it); needed for a package you built
#   --setup-link       the account is created only with a one-time setup link,
#                      made before the site goes live and printed at the end
#
# A scripted install can create the account itself:
#   --admin-user <name> --admin-email <address>
#   --admin-password-file <file>  the password, from a file only root can read
#   --admin-password-stdin        the password, one line on standard input
# The password is never a command-line value or an environment variable,
# and never goes into the install log. For example:
#   printf '%s' "$PW" | sudo ./install.sh --domain algo.example.com --email you@example.com \
#       --admin-user trader --admin-email you@example.com --admin-password-stdin --yes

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
common=$(common_sh install.sh "$@")
case "$common" in */common.sh) ;; *) exec bash "$common" "$@" ;; esac
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$common"

DOMAIN_ARG="" EMAIL="" VERSION="" DEB="" NO_TLS=0
while [ $# -gt 0 ]; do
    case "$1" in
        --domain) DOMAIN_ARG="${2:?--domain needs a value}"; shift 2 ;;
        --email) EMAIL="${2:?--email needs a value}"; shift 2 ;;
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
init_log install
note_skip_verify
detect_os native
detect_arch
check_web_ports
INSTANCE=main
read_admin_account
read_domain "$DOMAIN_ARG"
read_email "$EMAIL" "$DOMAIN" "$NO_TLS"
ask_host_questions

setup_timezone
setup_swap
install_host_packages
ensure_package "$DEB" "$VERSION"
create_native_instance "$INSTANCE" "$DOMAIN"
setup_nginx_common
setup_firewall
setup_site "$EMAIL" "$NO_TLS"
harden_host
setup_fail2ban
offer_root_keys_only
start_and_wait "$INSTANCE"
report_changes
print_summary "$INSTANCE" "$DOMAIN"
print_host_summary
print_account_step "$INSTANCE" "$DOMAIN"
scrub_password
