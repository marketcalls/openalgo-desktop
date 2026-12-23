#!/usr/bin/env bash
# OpenAlgo server in Docker on an Ubuntu or Debian server
# (docs/server-build.md, W10).
#
#   wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install-docker.sh
#   chmod +x install-docker.sh
#   sudo ./install-docker.sh
#
# The native install.sh with Docker in place of the package (the nginx
# files, the compose file and openalgo-ctl come from the release's signed
# package, unpacked, not installed). In order: asks
# for the domain and the email address for Let's Encrypt; the time zone
# (asked) and swap as install.sh; installs nginx, certbot and the firewall
# tools on the host; installs a pinned cosign (checked by its SHA-256);
# installs Docker from Docker's apt repository when it is missing; pulls
# ghcr.io/marketcalls/openalgo-server by digest (no build on the server) and
# refuses it unless cosign verifies its signature; writes
# /opt/openalgo-server/<instance>/docker-compose.yaml from the reference
# compose file with the next free ports (5000+n, 8765+n) and network
# (172.30.n.0/24) and the secret nginx proves itself with
# (/etc/openalgo/proxy/<instance>.secret, root only, and its copy for the
# container); sets up the same nginx site, certificate, firewall, security
# updates, kernel settings, journal cap and fail2ban (asked) as install.sh;
# starts the container and waits until it is healthy; and tells you to
# create your OpenAlgo account at once, on https://<domain>/setup, as
# install.sh does (or, with --setup-link, prints the one-time setup link the
# form then needs). Every question is asked at the start. Several domains on
# one server are several runs.
#
# The instance's name is its domain with dashes for dots. Changes of your
# own go in docker-compose.override.yaml beside the compose file.
#
# Options for unattended runs:
#   --domain <name>, --email <address>, --version <x.y.z>, --yes, --no-tls, --setup-link
#                     as install.sh
#   --image <ref>     use this image, already on the host, instead of pulling
#   --skip-verify     do not check the signatures of the image and the
#                     package its files come from (warns, and the install
#                     log records it); needed for an image you built
#   --admin-user, --admin-email, --admin-password-file, --admin-password-stdin   as install.sh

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
common=$(common_sh install-docker.sh "$@")
case "$common" in */common.sh) ;; *) exec bash "$common" "$@" ;; esac
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$common"

DOMAIN_ARG="" EMAIL="" VERSION="" IMAGE="" NO_TLS=0
while [ $# -gt 0 ]; do
    case "$1" in
        --domain) DOMAIN_ARG="${2:?--domain needs a value}"; shift 2 ;;
        --email) EMAIL="${2:?--email needs a value}"; shift 2 ;;
        --version) VERSION="${2:?--version needs a value}"; VERSION="${VERSION#v}"; shift 2 ;;
        --image) IMAGE="${2:?--image needs a value}"; shift 2 ;;
        --skip-verify) SKIP_VERIFY=1; shift ;;
        --yes) ASSUME_YES=1; shift ;;
        --no-tls) NO_TLS=1; shift ;;
        --admin-user) ADMIN_USER="${2:?--admin-user needs a value}"; shift 2 ;;
        --admin-email) ADMIN_EMAIL="${2:?--admin-email needs a value}"; shift 2 ;;
        --admin-password-file) ADMIN_PASSWORD_FILE="${2:?--admin-password-file needs a file}"; shift 2 ;;
        --admin-password-stdin) ADMIN_PASSWORD_STDIN=1; shift ;;
        --setup-link) SETUP_LINK=1; shift ;;
        -h | --help) sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown option $1 (see --help)." >&2; exit 2 ;;
    esac
done

# Docker's release key (https://docs.docker.com/engine/install/): the key
# downloaded for the apt repository must have this fingerprint.
DOCKER_KEY_FINGERPRINT=9DC858229FC7DD38854AE2D88D81803C0EBFCD88

# Docker Engine and Compose from Docker's apt repository, signed by its
# release key (checked against the fingerprint above), when Docker is
# missing.
install_docker() {
    if ! command -v docker >/dev/null 2>&1; then
        log_message "\nInstalling Docker from Docker's apt repository..." "$BLUE"
        local dir fingerprint codename
        apt_install gnupg
        # A folder of its own, not a fixed name in /tmp another user could
        # have made first.
        dir=$(mktemp -d)
        curl -fsSL -m 60 --retry 3 -o "${dir}/docker.asc" "https://download.docker.com/linux/${OS_ID}/gpg" \
            || check_status "Could not download Docker's signing key."
        fingerprint=$(gpg --batch --homedir "$dir" --with-colons --show-keys "${dir}/docker.asc" 2>/dev/null \
            | awk -F: '$1 == "fpr" && !seen++ { print $10 }')
        [ "$fingerprint" = "$DOCKER_KEY_FINGERPRINT" ] \
            || die "Docker's signing key has fingerprint ${fingerprint:-none}, not ${DOCKER_KEY_FINGERPRINT}, so Docker was not installed."
        install -d -m 0755 /etc/apt/keyrings
        install -m 0644 "${dir}/docker.asc" /etc/apt/keyrings/docker.asc
        rm -rf "$dir"
        codename=$(os_release_field VERSION_CODENAME)
        [ -n "$codename" ] || die "This server does not say its release's code name (/etc/os-release), which Docker's repository needs."
        # A release Docker does not publish yet would leave a source that
        # breaks every later apt-get update: checked first, never guessed.
        curl -fsS -m 60 --retry 3 -o /dev/null \
            "https://download.docker.com/linux/${OS_ID}/dists/${codename}/stable/binary-${ARCH}/Packages" \
            || die "Docker does not publish packages for ${OS_ID} ${codename} (${ARCH}) yet, so Docker was not installed. Install Docker yourself and run this again, or use the native install: install.sh."
        printf 'deb [arch=%s signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/%s %s stable\n' \
            "$ARCH" "$OS_ID" "$codename" > /etc/apt/sources.list.d/docker.list
        apt_ready=0
        apt_install docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
        CHANGED=1
    fi
    systemctl enable --now docker >> "$LOG_FILE" 2>&1 || check_status "Docker did not start."
    docker compose version >/dev/null 2>&1 || die "Docker Compose is missing (the docker-compose-plugin package)."
}

# The reference compose file with this instance's name, image, ports and
# network; every substitution is checked.
write_compose() {
    local offset="$1" image="$2" dest="$3" http ws
    http=$((OPENALGO_FIRST_HTTP_PORT + offset))
    ws=$((OPENALGO_FIRST_WS_PORT + offset))
    sed -e "s|^name: openalgo-server\$|name: openalgo-${INSTANCE}|" \
        -e "s|^    image: .*|    image: ${image}|" \
        -e "s|^    container_name: openalgo-server\$|    container_name: openalgo-${INSTANCE}|" \
        -e "s|\"127.0.0.1:\${HTTP_PORT:-5000}:5000\"|\"127.0.0.1:${http}:5000\"|" \
        -e "s|\"127.0.0.1:\${WS_PORT:-8765}:8765\"|\"127.0.0.1:${ws}:8765\"|" \
        -e "s|172\.30\.0\.|172.30.${offset}.|g" \
        "$(shared_file docker-compose.yaml)" > "${dest}.new"
    if ! grep -q "^name: openalgo-${INSTANCE}\$" "${dest}.new" \
        || ! grep -q "^    image: ${image}\$" "${dest}.new" \
        || ! grep -q "\"127.0.0.1:${http}:5000\"" "${dest}.new" \
        || ! grep -q "\"127.0.0.1:${ws}:8765\"" "${dest}.new" \
        || ! grep -q "trusted-proxy\", \"172\.30\.${offset}\.1\"" "${dest}.new" \
        || ! grep -qF '"--proxy-secret-file", "/run/secrets/proxy_secret"]' "${dest}.new" \
        || ! grep -q '^    file: ./proxy-secret$' "${dest}.new" \
        || grep -q 'HTTP_PORT:-\|WS_PORT:-' "${dest}.new"; then
        rm -f "${dest}.new"
        die "The reference compose file did not take this instance's settings."
    fi
    mv "${dest}.new" "$dest"
    chmod 0640 "$dest"
}

subnet_free() {
    local net subnets
    for net in $(docker network ls -q); do
        subnets=$(docker network inspect -f '{{range .IPAM.Config}}{{.Subnet}} {{end}}' "$net") || subnets=""
        case " ${subnets} " in *" 172.30.${1}.0/24 "*) return 1 ;; esac
    done
    return 0
}

create_docker_instance() {
    local dir="${OPENALGO_DOCKER_ROOT}/${INSTANCE}" offset image
    if [ -f "${dir}/docker-compose.yaml" ]; then
        keep_domain docker "$INSTANCE" "$DOMAIN"
        ensure_proxy_secret "$INSTANCE" docker
        upgrade_compose "$INSTANCE" || die "The compose file of ${INSTANCE} could not take the proxy secret."
        scripted_account_before_start docker "$INSTANCE"
        issue_setup_link_early docker "$INSTANCE" "$DOMAIN"
        log_message "Instance ${INSTANCE} for ${DOMAIN}: already set up." "$GREEN"
        return 0
    fi
    check_domain_free "$DOMAIN" "$INSTANCE"
    offset=$(next_free_offset)
    subnet_free "$offset" || die "Docker network 172.30.${offset}.0/24 is already in use on this host."
    if [ -n "$IMAGE" ]; then
        image=$(local_image "$IMAGE")
    else
        image=$(pull_image "${VERSION:-$(latest_version)}")
    fi
    install -d -m 0750 "$OPENALGO_DOCKER_ROOT" "$dir"
    ensure_proxy_secret "$INSTANCE" docker
    write_compose "$offset" "$image" "${dir}/docker-compose.yaml"
    compose "$INSTANCE" config -q || die "docker compose refused ${dir}/docker-compose.yaml."
    set_domain docker "$INSTANCE" "$DOMAIN"
    scripted_account docker "$INSTANCE"
    issue_setup_link_early docker "$INSTANCE" "$DOMAIN"
    CHANGED=1
    log_message "Instance ${INSTANCE}: ports $((OPENALGO_FIRST_HTTP_PORT + offset)) and $((OPENALGO_FIRST_WS_PORT + offset)) on 127.0.0.1, network 172.30.${offset}.0/24, ${image}." "$GREEN"
}

wait_healthy() {
    local i state
    for ((i = 0; i < 240; i += 3)); do
        state=$(docker inspect -f '{{.State.Health.Status}}' "$(compose "$INSTANCE" ps -q openalgo-server)" 2>/dev/null || true)
        [ "$state" = healthy ] && return 0
        sleep 3
    done
    die "The container did not become healthy (see: sudo openalgo-ctl logs ${INSTANCE})."
}

require_root
init_log install-docker
note_skip_verify
detect_os docker
detect_arch
check_web_ports
read_admin_account
read_domain "$DOMAIN_ARG"
read_email "$EMAIL" "$DOMAIN" "$NO_TLS"
INSTANCE=$(instance_for_domain "$DOMAIN")
ask_host_questions

setup_timezone
setup_swap
install_host_packages
# One release for the whole run, whatever is published meanwhile.
[ -n "$VERSION" ] || [ -n "$IMAGE" ] || VERSION=$(latest_version) || die "Could not ask GitHub for the latest release. Check this server's internet access, or name the release with --version."
install_cosign
install_docker
install_tools
create_docker_instance
setup_nginx_common
setup_firewall
setup_site "$EMAIL" "$NO_TLS"
harden_host
setup_fail2ban
offer_root_keys_only
start_and_wait "$INSTANCE"
wait_healthy
report_changes
print_summary "$INSTANCE" "$DOMAIN"
print_host_summary
print_account_step "$INSTANCE" "$DOMAIN"
scrub_password
