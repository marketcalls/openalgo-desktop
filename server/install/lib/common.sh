# shellcheck shell=bash
# Shared by the OpenAlgo server installers (install.sh, install-multi.sh,
# install-docker.sh, update.sh, change-domain.sh) and openalgo-ctl
# (docs/server-build.md, W9). Sourced, never run.
#
# Where things live on a server:
#   /etc/openalgo/<instance>.conf       ports of a native instance (HTTP_PORT, WS_PORT; no secrets)
#   /etc/openalgo/<instance>.domain     its domain
#   /etc/openalgo/proxy/<instance>.secret  the secret nginx proves itself to the
#                                       instance with (root, 0600; native and Docker)
#   /etc/openalgo/proxy/<instance>.nginx   the nginx line that sends it (root, 0600)
#   /var/lib/openalgo/<instance>        its data folder (owner openalgo, 0700); until
#                                       the account exists it may hold setup-link, the
#                                       one-time setup link's hash (owner only): while
#                                       it is there the setup page asks for the link
#   /opt/openalgo-server/<instance>     a Docker instance: docker-compose.yaml, domain and
#                                       proxy-secret (the secret's copy the container reads)
#   /var/backups/openalgo/<instance>    backups (root, 0700), outside the data
#                                       folder so a backup never copies the last one
#   /var/log/openalgo-install           installer logs
#   /etc/nginx/sites-available/openalgo-<instance>   the instance's site
# and the host settings every install writes (host hardening, below):
#   /etc/apt/apt.conf.d/51openalgo-security-updates   security updates, no reboot
#   /etc/needrestart/conf.d/90-openalgo.conf          never restart OpenAlgo or Docker
#   /etc/sysctl.d/90-openalgo-hardening.conf          kernel network settings
#   /etc/systemd/journald.conf.d/90-openalgo.conf     the journal's 1 GB cap
#   /etc/fail2ban/jail.d/openalgo.conf, filter.d/openalgo-signin.conf   (asked)
#   /etc/ssh/sshd_config.d/10-openalgo-root-keys-only.conf             (asked)

# No pipe into a command that stops reading early (grep -q, grep -m, head,
# awk with exit): the writer is then killed by SIGPIPE, and under pipefail a
# match reads as none, on some runs and not on others. 1.0.14 said that
# automatic security updates were off when they were on that way. Read the
# output first, then match it: `have=$(command)`, `grep -q ... <<< "$have"`.
# server/ci/test-pipes.sh refuses such a pipe.
set -euo pipefail

# A cron job's PATH has no sbin folder, where nginx, ufw, sshd and runuser are.
export PATH="${PATH}:/usr/local/sbin:/usr/sbin:/sbin"

OPENALGO_REPO="marketcalls/openalgo-desktop"
OPENALGO_IMAGE="ghcr.io/marketcalls/openalgo-server"
OPENALGO_CONF_DIR=/etc/openalgo
OPENALGO_PROXY_DIR=/etc/openalgo/proxy
# The header nginx sends the secret in (server::source::PROXY_SECRET_HEADER).
OPENALGO_PROXY_HEADER=X-OpenAlgo-Proxy-Secret
# The user and group the image runs as (Dockerfile, USER 1000:1000).
OPENALGO_IMAGE_UID=1000
OPENALGO_DATA_ROOT=/var/lib/openalgo
OPENALGO_DOCKER_ROOT=/opt/openalgo-server
OPENALGO_BACKUP_ROOT=/var/backups/openalgo
# openalgo-ctl backup's copies kept per instance; each new one removes the
# oldest beyond this. update.sh's own copy lives only for its update.
OPENALGO_BACKUPS_KEPT=5
OPENALGO_PACKAGE_CACHE=/var/cache/openalgo-server
# The package's openalgo-ctl, and the files and openalgo-ctl install-docker.sh
# and update.sh put on a host without the package (install_tools).
OPENALGO_PACKAGE_CTL=/usr/bin/openalgo-ctl
OPENALGO_TOOLS=/usr/local/share/openalgo-server
OPENALGO_TOOLS_CTL=/usr/local/bin/openalgo-ctl
OPENALGO_LOG_DIR=/var/log/openalgo-install
OPENALGO_JAIL_FILE=/etc/fail2ban/jail.d/openalgo.conf
OPENALGO_BIN=/usr/bin/openalgo-server
OPENALGO_USER=openalgo
OPENALGO_FIRST_HTTP_PORT=5000
OPENALGO_FIRST_WS_PORT=8765
# The identity that signs the image (W11): server.yml on master, keyless.
OPENALGO_COSIGN_IDENTITY='^https://github\.com/marketcalls/openalgo-desktop/\.github/workflows/server\.yml@refs/heads/master$'
# The identity that signs the .debs: release.yml, run by a version tag's
# push or by hand on master. The package's own Version binds it to the
# version asked for (verify_deb).
OPENALGO_DEB_IDENTITY='^https://github\.com/marketcalls/openalgo-desktop/\.github/workflows/release\.yml@refs/(tags/v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?|heads/master)$'
OPENALGO_COSIGN_ISSUER='https://token.actions.githubusercontent.com'
# The image label that carries the app's version (server.yml sets it from
# src-tauri/Cargo.toml); a version tag that names an image of another
# version is refused (check_image_version).
OPENALGO_VERSION_LABEL=org.opencontainers.image.version
# The cosign that checks it: a pinned release, its SHA-256 per architecture
# from the release's cosign_checksums.txt, kept apart from any cosign the
# server already has. Moving the pin is a reviewed change of these lines.
OPENALGO_COSIGN_VERSION=v3.1.7
OPENALGO_COSIGN_SHA256_amd64=51c91de4d1a42872db0067b48518175e8cb08f6c1d53c21bdc8cb1c552f53afe
OPENALGO_COSIGN_SHA256_arm64=c84ae4e7cf6e53144927a255cc74f160d737d916332d2e78eec681ec33b90977
OPENALGO_COSIGN=/usr/local/lib/openalgo-server/cosign

if [ -t 2 ]; then
    RED='\033[0;31m'
    GREEN='\033[0;32m'
    YELLOW='\033[1;33m'
    BLUE='\033[0;34m'
    NC='\033[0m'
else
    RED='' GREEN='' YELLOW='' BLUE='' NC=''
fi
LOG_FILE=/dev/null
ASSUME_YES=0
# Set to 1 by any step that changed the server; report_changes says so.
CHANGED=0
# 1 only with --skip-verify: the image's signature is not checked.
SKIP_VERIFY=0
# The answers ask_host_questions took up front (y or n); empty: asked when
# the step runs (ask_yes_no).
ANSWER_IST="" ANSWER_FAIL2BAN="" ANSWER_SIGNIN_JAIL="" ANSWER_ROOT_KEYS=""
# A scripted install's account (--admin-user, --admin-email and the
# password from --admin-password-file or --admin-password-stdin, read once
# by read_admin_account). Empty: the trader creates it on the site's setup
# page.
ADMIN_USER="" ADMIN_EMAIL="" ADMIN_PASSWORD_FILE="" ADMIN_PASSWORD_STDIN=0 ADMIN_PASSWORD=""
# 1 once this run created an account.
ACCOUNT_CREATED=0
# 1 with --setup-link (or yes to its question): a new instance asks for its
# one-time setup link from its first start, instead of showing the setup
# form to whoever opens the site first.
SETUP_LINK=0
# The setup link each new instance was given before its first start,
# printed at the end; in memory only, never in the log.
declare -A SETUP_LINK_SAID=()
# Bumped when an entry script needs functions an older common.sh lacks: an
# installed copy without this value is not used (each script's common_sh,
# which greps for this exact line). 1.0.14's scripts, kept on a server,
# take master's copy of this file without looking at it: what they call
# keeps its name and arguments.
# shellcheck disable=SC2034
OPENALGO_COMMON_API=6

# ---------------------------------------------------------------- messages

# Starts this run's log, /var/log/openalgo-install/<name>_<timestamp>.log.
init_log() {
    install -d -m 0700 "$OPENALGO_LOG_DIR"
    LOG_FILE="${OPENALGO_LOG_DIR}/${1}_$(date +%Y%m%d_%H%M%S).log"
    : > "$LOG_FILE"
    chmod 0600 "$LOG_FILE"
}

# A line for the operator, in colour on a terminal, plain in the log. On
# standard error, so a function whose output is captured can still talk.
log_message() {
    local message="$1" color="${2:-}"
    printf '%b\n' "${color}${message}${NC}" >&2
    printf '%b\n' "$message" >> "$LOG_FILE"
}

die() {
    log_message "Error: $1" "$RED"
    exit 1
}

# Use after a command that may fail: `some_command || check_status "what failed"`.
check_status() {
    local rc=$?
    if [ "$rc" -ne 0 ]; then
        die "$1"
    fi
}

require_root() {
    [ "$(id -u)" -eq 0 ] || die "Run this as root, for example: sudo $0"
}

# y or n for a question; the default answers an unattended run (--yes) and
# a run without a terminal.
ask_yes_no() {
    local question="$1" default="$2" hint answer=""
    if [ "$ASSUME_YES" -eq 1 ] || [ ! -t 0 ]; then
        [ "$default" = y ]
        return
    fi
    if [ "$default" = y ]; then hint="Y/n"; else hint="y/N"; fi
    read -r -p "$question [$hint]: " answer || answer=""
    answer="${answer:-$default}"
    case "$answer" in
        [Yy] | [Yy][Ee][Ss]) return 0 ;;
        *) return 1 ;;
    esac
}

# <answer> as taken up front (y or n), else <question> asked now with
# <default> (ask_yes_no).
answered_or_ask() {
    local answer="$1" question="$2" default="$3"
    case "$answer" in
        y) return 0 ;;
        n) return 1 ;;
    esac
    ask_yes_no "$question" "$default"
}

# y or n for ask_yes_no's answer to <question> (<default>), for a variable.
yes_or_no() {
    if ask_yes_no "$1" "$2"; then echo y; else echo n; fi
}

# The questions the host steps would ask later, asked together at the start
# on a terminal (not with --yes), so the rest of the run needs nobody. A
# step whose answer was taken here does not ask again; one not asked here
# asks when it runs.
ask_host_questions() {
    [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ] || return 0
    log_message "\nA few questions first; after them the installation runs on its own." "$BLUE"
    if [ "$(current_timezone)" != "Asia/Kolkata" ]; then
        ANSWER_IST=$(yes_or_no "$(ist_question)" y)
    fi
    if [ "$SETUP_LINK" -eq 0 ] && [ -z "$ADMIN_USER" ] \
        && [ "$(yes_or_no "$SETUP_LINK_QUESTION" n)" = y ]; then
        SETUP_LINK=1
    fi
    ANSWER_FAIL2BAN=$(yes_or_no "$FAIL2BAN_QUESTION" n)
    if [ "$ANSWER_FAIL2BAN" = y ]; then
        ANSWER_SIGNIN_JAIL=$(yes_or_no "$SIGNIN_JAIL_QUESTION" n)
    fi
    if root_keys_only_offered; then
        ANSWER_ROOT_KEYS=$(yes_or_no "$ROOT_KEYS_QUESTION" n)
    fi
}

# ---------------------------------------------------------------- the host

# Ubuntu 22.04 or newer and Debian 12 or newer for the native install,
# interim releases included; CI installs on the releases below, and a newer
# one gets a note, not a refusal. Docker installs also accept older Ubuntu
# and Debian releases, with a warning.
OPENALGO_TESTED_RELEASES="Ubuntu 22.04 and 24.04, Debian 12 and 13"

# One field of /etc/os-release, without its quotes. Read, never sourced:
# the file sets VERSION, which the installers use for the release.
os_release_field() {
    sed -n "s/^${1}=//p" /etc/os-release | sed -n 1p | tr -d "\"'"
}

# os_release_supported <ID> <VERSION_ID>: 0 for a release CI tests, 1 for
# a newer Ubuntu (YY.MM above 22.04) or Debian (above 13), 2 otherwise: an
# older release, another system, or no version number (Debian testing and
# unstable have none, and change under the package: refused, the safer
# side). server/ci/test-os-release.sh tests it.
os_release_supported() {
    local id="$1" version="$2" major minor
    case "${id} ${version}" in
        "ubuntu 22.04" | "ubuntu 24.04" | "debian 12" | "debian 13") return 0 ;;
    esac
    case "$id" in
        ubuntu)
            [[ "$version" =~ ^([0-9]+)\.([0-9]+)$ ]] || return 2
            major=$((10#${BASH_REMATCH[1]}))
            minor=$((10#${BASH_REMATCH[2]}))
            if ((major > 22 || (major == 22 && minor > 4))); then return 1; fi
            ;;
        debian)
            [[ "$version" =~ ^[0-9]+$ ]] || return 2
            if ((10#${version} > 13)); then return 1; fi
            ;;
    esac
    return 2
}

detect_os() {
    local mode="$1" rc=0
    [ -r /etc/os-release ] || die "This server does not say which Linux it runs (/etc/os-release)."
    OS_ID=$(os_release_field ID)
    OS_VERSION=$(os_release_field VERSION_ID)
    os_release_supported "$OS_ID" "$OS_VERSION" || rc=$?
    case "$rc" in
        0)
            log_message "System: ${OS_ID} ${OS_VERSION}" "$GREEN"
            return 0
            ;;
        1)
            log_message "System: ${OS_ID} ${OS_VERSION}. OpenAlgo is tested on ${OPENALGO_TESTED_RELEASES}, and newer releases are supported too. Continuing." "$YELLOW"
            return 0
            ;;
    esac
    if [ "$mode" = docker ] && { [ "$OS_ID" = ubuntu ] || [ "$OS_ID" = debian ]; }; then
        log_message "System: ${OS_ID} ${OS_VERSION:-without a version number}, not one OpenAlgo supports (Ubuntu 22.04 or newer, Debian 12 or newer; tested on ${OPENALGO_TESTED_RELEASES}). Continuing." "$YELLOW"
        return 0
    fi
    if [ "$mode" = docker ]; then
        die "This installer sets up Ubuntu or Debian servers, and this one runs ${OS_ID} ${OS_VERSION}. Run the image with docker-compose.yaml yourself (server/README.md)."
    fi
    die "The OpenAlgo server package is for Ubuntu 22.04 or newer and Debian 12 or newer (a numbered release, not testing or unstable), and this server runs ${OS_ID} ${OS_VERSION:-without a version number}. Use the Docker install instead: install-docker.sh."
}

detect_arch() {
    ARCH=$(dpkg --print-architecture)
    case "$ARCH" in
        amd64 | arm64) ;;
        *) die "OpenAlgo server runs on x64 (amd64) and ARM64 servers, and this one is ${ARCH}." ;;
    esac
}

apt_ready=0
apt_install() {
    if [ "$apt_ready" -eq 0 ]; then
        DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600 update -q \
            || check_status "Could not read the package lists (apt-get update)."
        apt_ready=1
    fi
    DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600 install -y -q "$@" \
        || check_status "Could not install: $*"
}

install_host_packages() {
    log_message "\nInstalling nginx, certbot, the firewall and tools..." "$BLUE"
    apt_install nginx certbot python3-certbot-nginx ufw curl jq openssl ca-certificates
}

# Market hours are in IST. The app keeps its own clock in IST whatever the
# server's zone, so this only makes logs and the shell easier to read.
current_timezone() {
    timedatectl show -p Timezone --value 2>/dev/null || echo unknown
}

ist_question() {
    echo "The server's time zone is $(current_timezone). Switch it to IST (Asia/Kolkata)?"
}

setup_timezone() {
    if [ "$(current_timezone)" = "Asia/Kolkata" ]; then
        log_message "Time zone: already IST." "$GREEN"
        return 0
    fi
    if answered_or_ask "$ANSWER_IST" "$(ist_question)" y; then
        timedatectl set-timezone Asia/Kolkata || check_status "Could not set the time zone."
        log_message "Time zone: IST." "$GREEN"
    fi
}

# A 3 GB swap file below 2 GB of memory, as the web's installer. Safe to run
# again: nothing is appended twice.
setup_swap() {
    local mem_mb swap_mb on
    mem_mb=$(awk '/MemTotal/ {print int($2 / 1024)}' /proc/meminfo)
    swap_mb=$(awk '/SwapTotal/ {print int($2 / 1024)}' /proc/meminfo)
    if [ "$mem_mb" -ge 2048 ] || [ "$swap_mb" -ge 2048 ]; then
        return 0
    fi
    log_message "\nThis server has ${mem_mb} MB of memory and ${swap_mb} MB of swap. Adding a 3 GB swap file..." "$YELLOW"
    # As the web, only with room to spare: 3 GB for the file and 1 GB left
    # for the app's data and logs.
    if [ ! -f /swapfile ] && [ "$(df -Pm / | awk 'NR == 2 {print $4}')" -lt 4096 ]; then
        log_message "Not enough free disk for a 3 GB swap file (4 GB free needed), so none was added. The installation continues." "$YELLOW"
        return 0
    fi
    if [ ! -f /swapfile ]; then
        fallocate -l 3G /swapfile || dd if=/dev/zero of=/swapfile bs=1M count=3072 \
            || check_status "Could not create /swapfile."
        chmod 600 /swapfile
        mkswap /swapfile >/dev/null || check_status "Could not prepare /swapfile."
    fi
    on=$(swapon --show=NAME --noheadings) || on=""
    grep -qx /swapfile <<< "$on" || swapon /swapfile || check_status "Could not turn on /swapfile."
    grep -q '^/swapfile ' /etc/fstab || echo '/swapfile none swap sw 0 0' >> /etc/fstab
    printf 'vm.swappiness=10\n' > /etc/sysctl.d/90-openalgo-swap.conf
    sysctl -q -p /etc/sysctl.d/90-openalgo-swap.conf || true
    log_message "Swap file on." "$GREEN"
}

# ---------------------------------------------------------------- the domain

validate_domain() {
    [[ "$1" =~ ^[a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?(\.[a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?)*\.[a-zA-Z]{2,}$ ]]
}

# The domain from --domain, or asked for.
read_domain() {
    local d="${1:-}"
    while true; do
        if [ -z "$d" ]; then
            [ -t 0 ] || die "Give the domain with --domain."
            read -r -p "Your domain for OpenAlgo (for example algo.example.com): " d || d=""
        fi
        d=$(printf '%s' "$d" | tr '[:upper:]' '[:lower:]')
        if validate_domain "$d"; then
            DOMAIN="$d"
            return 0
        fi
        log_message "\"$d\" is not a domain name. Use one such as algo.example.com." "$RED"
        [ -t 0 ] || exit 1
        d=""
    done
}

# The address offered when no --email is given: admin@ the registered
# domain (the web's rule).
default_email() {
    local d="$1"
    if [[ "$d" =~ ^[^.]+\.[^.]+\.[^.]+$ ]]; then
        echo "admin@${d#*.}"
    else
        echo "admin@${d}"
    fi
}

valid_email() {
    [[ "$1" =~ ^[^@[:space:]]+@[^@[:space:]]+\.[a-zA-Z]{2,}$ ]]
}

# Sets EMAIL, the contact address of this server's Let's Encrypt account:
# --email (<given>), else asked on a terminal, else admin@ the domain, so an
# unattended run (--yes, or no terminal) still installs. Let's Encrypt keeps
# one account per server, made with the first certificate; a later address
# does not replace it, so with an account already there nothing is asked.
# With --no-tls (tests) no certificate is requested and nothing is asked.
read_email() {
    local given="$1" domain="$2" no_tls="$3" fallback answer
    fallback=$(default_email "$domain")
    EMAIL="${given:-$fallback}"
    [ "$no_tls" -eq 0 ] || return 0
    if [ -n "$given" ] && ! valid_email "$given"; then
        die "\"${given}\" is not an email address (--email)."
    fi
    if compgen -G "/etc/letsencrypt/accounts/*/directory/*/regr.json" >/dev/null; then
        log_message "This server already has a Let's Encrypt account; its notices go to the address it was made with (see: sudo certbot show_account; change: sudo certbot update_account --email <address>)." "$NC"
        return 0
    fi
    while [ -z "$given" ] && [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ]; do
        read -r -p "Email address for Let's Encrypt's notices [${fallback}]: " answer || answer=""
        answer="${answer:-$fallback}"
        if valid_email "$answer"; then
            EMAIL="$answer"
            break
        fi
        log_message "\"${answer}\" is not an email address." "$RED"
    done
    log_message "Let's Encrypt's notices go to ${EMAIL} (change later: sudo certbot update_account --email <address>). certbot renews the certificate on its own." "$NC"
}

valid_instance_name() {
    [[ "$1" =~ ^[a-z0-9][a-z0-9-]{0,40}$ ]]
}

# Whether a name given on the command line can be an existing instance's: a
# native one (valid_instance_name) or a Docker one (its domain, dots made
# dashes). Never a path: the name is joined to folders and unit names.
instance_name_ok() {
    [[ "$1" =~ ^[a-z0-9][a-z0-9-]{0,252}$ ]]
}

# The instance name a domain gets in a Docker install: dots become dashes.
instance_for_domain() {
    printf '%s' "$1" | tr '.' '-'
}

# ---------------------------------------------------------------- instances

native_instances() {
    local f n
    for f in "$OPENALGO_CONF_DIR"/*.conf; do
        [ -f "$f" ] || continue
        n=$(basename "$f" .conf)
        valid_instance_name "$n" && echo "$n"
    done
    return 0
}

docker_instances() {
    local f
    for f in "$OPENALGO_DOCKER_ROOT"/*/docker-compose.yaml; do
        [ -f "$f" ] || continue
        basename "$(dirname "$f")"
    done
    return 0
}

instance_kind() {
    if [ -f "${OPENALGO_CONF_DIR}/${1}.conf" ]; then
        echo native
    elif [ -f "${OPENALGO_DOCKER_ROOT}/${1}/docker-compose.yaml" ]; then
        echo docker
    else
        return 1
    fi
}

# The file with an instance's domain: one that is there says its address was
# set. Beside it, <file>.moving names the domain change-domain.sh has begun
# to move it to and has not finished.
domain_file() {
    case "$(instance_kind "$1")" in
        native) echo "${OPENALGO_CONF_DIR}/${1}.domain" ;;
        docker) echo "${OPENALGO_DOCKER_ROOT}/${1}/domain" ;;
    esac
}

instance_domain() {
    cat "$(domain_file "$1")" 2>/dev/null || true
}

# The HTTP port of an instance, from its file.
instance_http_port() {
    case "$(instance_kind "$1")" in
        native) sed -n 's/^HTTP_PORT=\([0-9]*\)$/\1/p' "${OPENALGO_CONF_DIR}/${1}.conf" ;;
        docker) sed -n 's/.*"127\.0\.0\.1:\([0-9]*\):5000".*/\1/p' "${OPENALGO_DOCKER_ROOT}/${1}/docker-compose.yaml" ;;
    esac
}

instance_ws_port() {
    case "$(instance_kind "$1")" in
        native) sed -n 's/^WS_PORT=\([0-9]*\)$/\1/p' "${OPENALGO_CONF_DIR}/${1}.conf" ;;
        docker) sed -n 's/.*"127\.0\.0\.1:\([0-9]*\):8765".*/\1/p' "${OPENALGO_DOCKER_ROOT}/${1}/docker-compose.yaml" ;;
    esac
}

port_listening() {
    [ -n "$(ss -Hltn "sport = :$1" 2>/dev/null)" ]
}

# The first offset n whose ports (5000+n, 8765+n) no instance uses and
# nothing listens on. Docker instances also take subnet 172.30.n.0/24.
next_free_offset() {
    local n used i
    used=" "
    for i in $(native_instances) $(docker_instances); do
        used="${used}$(instance_http_port "$i") $(instance_ws_port "$i") "
    done
    for n in $(seq 0 200); do
        case "$used" in *" $((OPENALGO_FIRST_HTTP_PORT + n)) "* | *" $((OPENALGO_FIRST_WS_PORT + n)) "*) continue ;; esac
        port_listening $((OPENALGO_FIRST_HTTP_PORT + n)) && continue
        port_listening $((OPENALGO_FIRST_WS_PORT + n)) && continue
        echo "$n"
        return 0
    done
    die "No free pair of ports from ${OPENALGO_FIRST_HTTP_PORT} and ${OPENALGO_FIRST_WS_PORT}."
}

# Whether the app at 127.0.0.1:<port> answers /api/v1/ping (a locked 503
# counts: it waits for the trader).
app_answers() {
    local code
    code=$(curl -s -o /dev/null -m 5 -w '%{http_code}' -X POST -H 'Content-Type: application/json' \
        -d '{}' "http://127.0.0.1:${1}/api/v1/ping" || true)
    [ -n "$code" ] && [ "$code" != "000" ]
}

wait_for_app() {
    local port="$1" seconds="${2:-180}" i
    for ((i = 0; i < seconds; i += 2)); do
        app_answers "$port" && return 0
        sleep 2
    done
    return 1
}

# ---------------------------------------------------------------- native instances

# The server binary as the service user, so every file it writes keeps the
# service's owner and mode.
as_service() {
    runuser -u "$OPENALGO_USER" -- "$OPENALGO_BIN" "$@"
}

# Sets where traders reach the instance. The instance must be stopped.
configure_public_address() {
    local kind="$1" instance="$2" domain="$3"
    run_server_command "$kind" "$instance" config set host_server "https://${domain}" \
        || check_status "Could not set the server's address."
    run_server_command "$kind" "$instance" config set websocket_url "wss://${domain}/ws" \
        || check_status "Could not set the feed's address."
}

# Sets the instance's public address, then writes its domain file: a file
# that is there says the address was set. The instance must be stopped.
set_domain() {
    local kind="$1" instance="$2" domain="$3"
    configure_public_address "$kind" "$instance" "$domain"
    printf '%s\n' "$domain" > "$(domain_file "$instance")"
}

# Refuses to set up <instance>, whose files are there, for a domain other
# than its own. One without a domain was cut short before its address was
# set, and would refuse every request for it: set now.
keep_domain() {
    local kind="$1" instance="$2" domain="$3" have
    have=$(instance_domain "$instance")
    if [ -z "$have" ]; then
        check_domain_free "$domain" "$instance"
        set_domain "$kind" "$instance" "$domain"
        CHANGED=1
    elif [ "$have" != "$domain" ]; then
        die "Instance ${instance} already serves ${have}. To move it to ${domain}, use change-domain.sh."
    fi
}

# `openalgo-server <command> --data <folder> <rest>`, native or Docker, as
# the service's user (the data folder's owner; the commands refuse a folder
# another user owns). setup, reset and two-factor ask on the terminal, so in
# Docker they get one (-it), and refuse while a server holds the folder,
# which is why the instance is stopped first; a scripted setup
# (--password-stdin) reads its standard input instead (-T). setup-link
# runs beside a running server.
run_server_command() {
    local kind="$1" instance="$2" command="$3" tty=(-T) arg
    shift 3
    if [ "$kind" = native ]; then
        as_service "$command" --data "${OPENALGO_DATA_ROOT}/${instance}" "$@"
    else
        case "$command" in setup | reset | two-factor) tty=(-it) ;; esac
        for arg in "$@"; do
            [ "$arg" = --password-stdin ] && tty=(-T)
        done
        compose "$instance" run --rm --no-deps "${tty[@]}" openalgo-server "$command" --data /data "$@"
    fi
}

# ---------------------------------------------------------------- the account (W6)
# Two-factor sign-in is off until the trader turns it on (Profile, TOTP
# tab, or sudo openalgo-ctl two-factor on). By default an install asks
# nothing about the account: as on OpenAlgo web, whoever opens the site
# first fills in its setup form, and the install ends by telling the trader
# to do so at once (print_account_step). With --setup-link the instance asks
# for a one-time setup link instead, issued before its first start
# (issue_setup_link_early) and printed at the end. A scripted install gives
# the account with --admin-user, --admin-email and the password from
# --admin-password-file or --admin-password-stdin: never as a value on the
# command line or in the environment, never into the install log.

SETUP_LINK_QUESTION="Require a one-time setup link to create your OpenAlgo account? Without one, whoever opens the site first can create the account, so open it as soon as the installation ends."

# The rules auth_service::validate_password_strength holds a password to.
password_strong() {
    local p="$1" special='[!@#$%^&*]'
    [ "${#p}" -ge 8 ] && [[ "$p" =~ [A-Z] ]] && [[ "$p" =~ [a-z] ]] && [[ "$p" =~ [0-9] ]] && [[ "$p" =~ $special ]]
}

# Reads the scripted account's password once: from --admin-password-file
# (a regular file owned by root that no group or other user may read) or
# from standard input (--admin-password-stdin, one line; typed without echo
# on a terminal). Refuses half-given flags before anything is installed.
read_admin_account() {
    local mode owner
    if [ -z "$ADMIN_USER" ] && [ -z "$ADMIN_EMAIL" ] && [ -z "$ADMIN_PASSWORD_FILE" ] \
        && [ "$ADMIN_PASSWORD_STDIN" -eq 0 ]; then
        return 0
    fi
    [ -n "$ADMIN_USER" ] && [ -n "$ADMIN_EMAIL" ] \
        || die "A scripted account needs --admin-user and --admin-email, with --admin-password-file or --admin-password-stdin."
    [ "${#ADMIN_USER}" -le 80 ] && [[ "$ADMIN_USER" =~ ^[^[:space:][:cntrl:]]+$ ]] \
        || die "\"${ADMIN_USER}\" is not a user name: up to 80 characters, no spaces (--admin-user)."
    valid_email "$ADMIN_EMAIL" || die "\"${ADMIN_EMAIL}\" is not an email address (--admin-email)."
    if [ -n "$ADMIN_PASSWORD_FILE" ] && [ "$ADMIN_PASSWORD_STDIN" -eq 1 ]; then
        die "Give the password with --admin-password-file or --admin-password-stdin, not both."
    fi
    if [ -n "$ADMIN_PASSWORD_FILE" ]; then
        [ -f "$ADMIN_PASSWORD_FILE" ] && [ ! -L "$ADMIN_PASSWORD_FILE" ] \
            || die "${ADMIN_PASSWORD_FILE} is not a file (--admin-password-file)."
        read -r owner mode < <(stat -c '%u %a' "$ADMIN_PASSWORD_FILE")
        [ "$owner" = 0 ] && [ $((8#${mode} & 8#077)) -eq 0 ] \
            || die "${ADMIN_PASSWORD_FILE} must belong to root and be readable by root only (sudo chown root: ${ADMIN_PASSWORD_FILE}; sudo chmod 600 ${ADMIN_PASSWORD_FILE}). Nothing was installed."
        # read fails on a last line without its newline, and on an empty
        # file: the rules below then say what is missing.
        IFS= read -r ADMIN_PASSWORD < "$ADMIN_PASSWORD_FILE" || true
    elif [ "$ADMIN_PASSWORD_STDIN" -eq 1 ]; then
        if [ -t 0 ]; then
            IFS= read -r -s -p "Password for ${ADMIN_USER} (not shown): " ADMIN_PASSWORD || true
            echo >&2
        else
            IFS= read -r ADMIN_PASSWORD || true
        fi
    else
        die "A scripted account needs its password: --admin-password-file <file> or --admin-password-stdin."
    fi
    password_strong "$ADMIN_PASSWORD" \
        || die "The account's password needs at least 8 characters, with an uppercase letter, a lowercase letter, a number and one of !@#\$%^&*. Nothing was installed."
    log_message "The OpenAlgo account ${ADMIN_USER} will be created with the password given (not shown or logged); two-factor sign-in stays off." "$NC"
}

# Creates the scripted account on a stopped instance with
# `openalgo-server setup --password-stdin`: the password reaches it through
# a pipe from printf (a shell builtin, so it is in no process list). An
# account already there is left as it is. An account that could not be
# created stops the install with the instance stopped: a scripted install
# never falls back to the site's open setup form.
scripted_account() {
    local kind="$1" instance="$2" said
    [ -n "$ADMIN_USER" ] || return 0
    mark_offline "$instance"
    if said=$(printf '%s\n' "$ADMIN_PASSWORD" | run_server_command "$kind" "$instance" setup \
        --user "$ADMIN_USER" --email "$ADMIN_EMAIL" --password-stdin 2>&1); then
        log_message "$said" "$GREEN"
        case "$said" in *"was created"*) ACCOUNT_CREATED=1 ;; esac
        back_online "$instance"
        return 0
    fi
    log_message "$said" "$YELLOW"
    scrub_password
    take_offline "$instance"
    die "The OpenAlgo account of ${instance} was not created, so ${instance} was left stopped (its site would have shown the open setup form). Fix the cause above and run the installer again with the same options."
}

# A scripted install's account for <instance> of <kind> that a run set up
# before (an install interrupted after writing its files, or run again):
# created before anything starts the instance, so its site never shows
# the open setup form. A running instance that has its account is left
# alone, but only when it says so: any other answer (none, an error, or
# still waiting) stops it first (setup needs the data folder to itself),
# and setup leaves an account already there as it is.
scripted_account_before_start() {
    local kind="$1" instance="$2"
    [ -n "$ADMIN_USER" ] || return 0
    if instance_running "$instance"; then
        wait_for_app "$(instance_http_port "$instance")" 60 || true
        if setup_says "$instance" '"needs_setup": *false'; then
            back_online "$instance"
            return 0
        fi
        stop_or_offline "$instance"
    fi
    scripted_account "$kind" "$instance"
}

# What <instance> (running) says in /auth/check-setup.
check_setup() {
    curl -s -m 10 -H "Host: $(instance_domain "$1")" \
        "http://127.0.0.1:$(instance_http_port "$1")/auth/check-setup"
}

# Whether <instance> (running) answers /auth/check-setup with <pattern>.
setup_says() {
    local said
    said=$(check_setup "$1") || return 1
    grep -q -- "$2" <<< "$said"
}

# Whether <instance> (running) still waits for its account.
needs_account() {
    setup_says "$1" '"needs_setup": *true'
}

# Whether <instance> (running) asks for its setup link.
asks_for_setup_link() {
    setup_says "$1" '"needs_setup_link": *true'
}

# With --setup-link, <instance> of <kind> for <domain> gets its setup link
# before it is (re)started, so its site never shows the open setup form:
# a new instance before its first start, and one a run set up before (an
# install interrupted after writing its files) before this run starts it.
# The link is printed at the end. An account already there needs none. A
# link that cannot be made stops the install with the instance stopped.
issue_setup_link_early() {
    local kind="$1" instance="$2" domain="$3" said rc=0
    [ "$SETUP_LINK" -eq 1 ] || return 0
    mark_offline "$instance"
    said=$(run_server_command "$kind" "$instance" setup-link --site "https://${domain}" 2>&1) || rc=$?
    case "$rc" in
        0)
            SETUP_LINK_SAID[$instance]="$said"
            printf 'A setup link for %s was made before the instance was started (printed at the end, not kept in this log).\n' \
                "$instance" >> "$LOG_FILE"
            back_online "$instance"
            return 0
            ;;
        # The account exists (openalgo-server's own exit code; never the
        # text, which a container runtime's messages share).
        3) back_online "$instance"; return 0 ;;
    esac
    log_message "$said" "$YELLOW"
    no_open_form "$instance"
}

# Stops <instance> and the install when it would otherwise serve the open
# setup form against --setup-link.
no_open_form() {
    take_offline "$1"
    die "No setup link could be made for ${1}, so it was left stopped (its site would have shown the open setup form). Fix the cause above and run this again."
}

# Takes <instance> offline so that it stays off, on every path that
# refuses to serve the open setup form: a native unit stopped and disabled
# (a reboot does not start it), a Docker instance's container removed (its
# data volume kept), and a marker (offline_marker) that keeps
# start_instance, start_and_wait, openalgo-ctl restart and update.sh from
# starting it. Only a run whose scripted account or setup link then
# succeeds clears the marker (back_online). If it is still running, says
# so loudly: its site is open to whoever finds it.
take_offline() {
    local instance="$1" kind
    kind=$(instance_kind "$instance")
    case "$kind" in
        native) systemctl disable --now "openalgo@${instance}" >> "$LOG_FILE" 2>&1 || true ;;
        docker) compose "$instance" down >> "$LOG_FILE" 2>&1 || true ;;
    esac
    if ! write_offline_marker "$instance"; then
        # A second block, which kept_offline reads too and only back_online
        # lifts: a native unit masked, a Docker instance's own marker.
        local held=nothing
        if [ "$kind" = native ]; then
            if systemctl mask "openalgo@${instance}" >> "$LOG_FILE" 2>&1; then
                held="only its masked unit (sudo systemctl unmask openalgo@${instance} lifts it)"
            fi
        elif : > "$(docker_offline_marker "$instance")" 2> /dev/null; then
            held="only $(docker_offline_marker "$instance")"
        fi
        log_message "WARNING: $(offline_marker "$instance") could not be written, so ${held} keeps ${instance} from starting again with the open setup form." "$RED" || true
    fi
    if instance_running "$instance"; then
        log_message "WARNING: ${instance} could not be stopped, so its site still shows the open setup form: whoever opens https://$(instance_domain "$instance")/setup can create the OpenAlgo account. Stop it now: sudo systemctl disable --now openalgo@${instance} (Docker: sudo docker compose down, in ${OPENALGO_DOCKER_ROOT}/${instance})." "$RED"
    fi
    return 0
}

# The file that marks <instance> as taken offline by take_offline.
offline_marker() {
    printf '%s/offline/%s\n' "$OPENALGO_CONF_DIR" "$1"
}

# A Docker instance's own offline marker, for when offline_marker cannot
# be written.
docker_offline_marker() {
    printf '%s/%s/.offline\n' "$OPENALGO_DOCKER_ROOT" "$1"
}

# Whether a native unit is masked (the printed word: is-enabled exits
# non-zero for other states too).
unit_masked() {
    [ "$(systemctl is-enabled "openalgo@${1}" 2> /dev/null || true)" = masked ]
}

# Whether <instance> was taken offline (its marker, a Docker instance's
# own marker, or a masked unit); says how to bring it back.
kept_offline() {
    local instance="$1" way
    if [ -e "$(offline_marker "$instance")" ]; then
        way="delete $(offline_marker "$instance")"
    elif [ -e "$(docker_offline_marker "$instance")" ]; then
        way="delete $(docker_offline_marker "$instance")"
    elif [ "$(instance_kind "$instance")" = native ] && unit_masked "$instance"; then
        way="unmask it: sudo systemctl unmask openalgo@${instance}"
    else
        return 1
    fi
    log_message "${instance} was taken offline because its account or setup link could not be made, so it is not started (its site would show the open setup form). Run the installer again with the same options; to serve the open form anyway, ${way}." "$RED" || true
    return 0
}

write_offline_marker() {
    local marker
    marker=$(offline_marker "$1")
    mkdir -p "${marker%/*}" && chmod 700 "${marker%/*}" && : > "$marker"
}

# Marks <instance> offline before its account or setup link is attempted,
# so a run that dies half-way leaves it offline; only success clears the
# mark (back_online). A mark that cannot be written stops the install
# before anything can start the instance.
mark_offline() {
    write_offline_marker "$1" && return 0
    take_offline "$1"
    die "$(offline_marker "$1") could not be written, so ${1} was not set up. Check the disk and /etc/openalgo, then run the installer again."
}

# Lifts every block take_offline set: only a made account, a made setup
# link or an account confirmed to exist calls it.
back_online() {
    rm -f "$(offline_marker "$1")" "$(docker_offline_marker "$1")" 2> /dev/null || true
    if [ "$(instance_kind "$1")" = native ] && unit_masked "$1"; then
        systemctl unmask "openalgo@${1}" >> "$LOG_FILE" 2>&1 || true
    fi
}

# Stops <instance> before its account is made; one that cannot be stopped
# is taken offline and the install stops.
stop_or_offline() {
    stop_instance "$1" && return 0
    take_offline "$1"
    die "${1} could not be stopped to create its OpenAlgo account. Fix the cause (sudo openalgo-ctl logs ${1}) and run the installer again."
}

# A setup link of <instance> (the text setup-link printed), shown for the
# operator only: on the terminal (standard error), never into the install
# log, which records only that a link was printed.
show_setup_link() {
    printf '\n%b%s%b\n\n' "$GREEN" "$2" "$NC" >&2
    printf 'A setup link for %s was printed (not kept in this log).\n' "$1" >> "$LOG_FILE"
}

# A new setup link of <instance>, shown as show_setup_link does.
print_setup_link() {
    local instance="$1" domain="$2" said
    if ! said=$(run_server_command "$(instance_kind "$instance")" "$instance" setup-link \
        --site "https://${domain}" 2>&1); then
        log_message "$said" "$YELLOW"
        return 1
    fi
    show_setup_link "$instance" "$said"
}

# The last step for each instance's account: the scripted account if one
# was given and none exists yet (an instance that existed before this run
# is stopped meanwhile); else, while no account exists, the setup link for
# an instance that asks for one (made before its first start, or a new
# one), or the plain instruction to create the account now; an account
# already there is left as it is, and the run says so.
print_account_step() {
    local instance="$1" domain="$2" kind
    kind=$(instance_kind "$instance")
    if needs_account "$instance" && [ -n "$ADMIN_USER" ]; then
        stop_or_offline "$instance"
        scripted_account "$kind" "$instance"
        start_and_wait "$instance"
    fi
    if needs_account "$instance"; then
        local made="${SETUP_LINK_SAID[$instance]:-}"
        if [ -z "$made" ] && [ "$SETUP_LINK" -eq 0 ] && ! asks_for_setup_link "$instance"; then
            log_message "\nOpen https://${domain}/setup now and create your OpenAlgo account. Until you do, anyone who opens the site can create it." "$YELLOW"
            log_message "To require a one-time setup link instead, run: sudo openalgo-ctl setup-link ${instance} (or install with --setup-link). Two-factor sign-in is off; turn it on later on Profile, TOTP tab, recommended for a server on the internet." "$NC"
            return 0
        fi
        log_message "\nCreate your OpenAlgo account in the browser with this one-time link (two-factor sign-in is off; turn it on later on Profile, TOTP tab, recommended for a server on the internet):" "$BLUE"
        if [ -n "$made" ]; then
            show_setup_link "$instance" "$made"
        elif ! print_setup_link "$instance" "$domain"; then
            # Never leave a site serving the open form against --setup-link.
            if [ "$SETUP_LINK" -eq 1 ] && ! asks_for_setup_link "$instance"; then
                no_open_form "$instance"
            fi
            log_message "No setup link was made. Run: sudo openalgo-ctl setup-link ${instance}" "$YELLOW"
        fi
        log_message "Lost the link, or it expired (7 days)? Run: sudo openalgo-ctl setup-link ${instance}" "$NC"
    elif [ "$ACCOUNT_CREATED" -eq 1 ]; then
        log_message "The OpenAlgo account of ${instance} was created. Sign in at https://${domain} with its password." "$GREEN"
    else
        log_message "The OpenAlgo account of ${instance} already exists; nothing about it was changed." "$GREEN"
    fi
}

# Removes the scripted account's password from this run's log, in case any
# command echoed it (none should), and from memory. Bash only: the password
# is never an argument of another program.
scrub_password() {
    local line tmp
    if [ -n "$ADMIN_PASSWORD" ] && [ -f "$LOG_FILE" ] && [ "$LOG_FILE" != /dev/null ]; then
        tmp="${LOG_FILE}.scrub"
        : > "$tmp"
        chmod 0600 "$tmp"
        while IFS= read -r line || [ -n "$line" ]; do
            printf '%s\n' "${line//"$ADMIN_PASSWORD"/<password removed>}"
        done < "$LOG_FILE" > "$tmp"
        mv "$tmp" "$LOG_FILE"
    fi
    ADMIN_PASSWORD=""
}

stop_instance() {
    case "$(instance_kind "$1")" in
        native) systemctl stop "openalgo@${1}" ;;
        docker) compose "$1" stop ;;
    esac
}

start_instance() {
    kept_offline "$1" && return 1
    case "$(instance_kind "$1")" in
        native) systemctl start "openalgo@${1}" ;;
        docker) compose "$1" up -d ;;
    esac
}

instance_running() {
    case "$(instance_kind "$1")" in
        native) systemctl is-active --quiet "openalgo@${1}" ;;
        docker) [ -n "$(compose "$1" ps --status running -q openalgo-server 2>/dev/null)" ] ;;
    esac
}

# Instances this run stopped for a while. An entry script sets
# `trap start_stopped EXIT`, so a step that dies (die exits the script, even
# inside `|| rc=1`: the package manager's lock held past its timeout, a full
# disk), Ctrl+C or a lost SSH session does not leave traders offline: each
# one that is not running is started again (security review 2026-12-20),
# unless it is kept offline (start_instance). Nothing here may stop the
# loop, a message to a terminal that is gone included.
STOPPED=()
stop_for_now() {
    STOPPED+=("$1")
    stop_instance "$1"
}

start_stopped() {
    local i
    for i in "${STOPPED[@]}"; do
        instance_running "$i" && continue
        log_message "Starting ${i} again (sign in afterwards)." "$YELLOW" || true
        start_instance "$i" || log_message "${i} did not start (see: sudo openalgo-ctl logs ${i})." "$RED" || true
    done
}

# Refuses (exits) unless it is between 00:30 and 08:00 IST or <force> is 1:
# after MCX's evening session, which runs to 23:55, and before the 09:00
# pre-open, with time to sign in again. Crypto trades around the clock, so a
# crypto run is interrupted whenever OpenAlgo restarts. <what> is what
# restarts it, for the message.
refuse_market_hours() {
    local force="$1" what="$2" now
    now=$(TZ=Asia/Kolkata date +%H%M)
    if [ "$force" -eq 0 ] && { [ "$((10#$now))" -lt 30 ] || [ "$((10#$now))" -ge 800 ]; }; then
        die "It is ${now:0:2}:${now:2} IST. ${what} restarts OpenAlgo, which then waits for you to sign in, so it runs only between 00:30 and 08:00 IST, after MCX closes and before the market opens. To do it now anyway: --force."
    fi
}

# ---------------------------------------------------------------- Docker instances

# docker compose in the instance's folder, so a docker-compose.override.yaml
# there (the operator's own changes) applies as Compose documents.
compose() {
    local instance="$1"
    shift
    (cd "${OPENALGO_DOCKER_ROOT}/${instance}" && docker compose "$@")
}

# The host folder behind an instance's data volume.
docker_data_path() {
    local volume
    volume=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}' \
        "$(compose "$1" ps -a -q openalgo-server | sed -n 1p)")
    docker volume inspect -f '{{.Mountpoint}}' "$volume"
}

instance_data_path() {
    case "$(instance_kind "$1")" in
        native) echo "${OPENALGO_DATA_ROOT}/${1}" ;;
        docker) docker_data_path "$1" ;;
    esac
}

# ------------------------------------------ the image's and package's signatures
# Fail closed (W11): an image is used only once the pinned cosign has checked
# that server.yml on master signed it, and a package only once it has
# checked that release.yml signed it. Only --skip-verify skips the check,
# and says so on the screen and in the install log.

# --skip-verify, after init_log so the log records it.
note_skip_verify() {
    [ "$SKIP_VERIFY" -eq 1 ] || return 0
    log_message "WARNING: --skip-verify: the signatures of the image and the package will NOT be checked. Anyone who can change the image or package you download, or the one on this server, can run their code with your broker session. Use it only for an image or package you built or checked yourself." "$RED"
}

cosign_sum() {
    case "${ARCH:?}" in
        amd64) echo "$OPENALGO_COSIGN_SHA256_amd64" ;;
        arm64) echo "$OPENALGO_COSIGN_SHA256_arm64" ;;
    esac
}

# The pinned cosign at OPENALGO_COSIGN, downloaded and checked by its
# SHA-256 unless already there and intact.
install_cosign() {
    local want tmp
    [ "$SKIP_VERIFY" -eq 0 ] || return 0
    want=$(cosign_sum)
    if [ -x "$OPENALGO_COSIGN" ] && [ "$(sha256sum "$OPENALGO_COSIGN" | cut -d' ' -f1)" = "$want" ]; then
        return 0
    fi
    log_message "\nInstalling cosign ${OPENALGO_COSIGN_VERSION}, which checks the signatures of the image and the package..." "$BLUE"
    tmp=$(mktemp)
    if ! curl -fsSL -m 300 --retry 3 -o "$tmp" \
        "https://github.com/sigstore/cosign/releases/download/${OPENALGO_COSIGN_VERSION}/cosign-linux-${ARCH}"; then
        rm -f "$tmp"
        die "Could not download cosign, which checks the signatures of the image and the package, so nothing was installed. Check this server's internet access and run the installer again."
    fi
    if [ "$(sha256sum "$tmp" | cut -d' ' -f1)" != "$want" ]; then
        rm -f "$tmp"
        die "The cosign download did not match its published checksum, so it was not used and nothing was installed."
    fi
    install -D -m 0755 -o root -g root "$tmp" "$OPENALGO_COSIGN"
    rm -f "$tmp"
    echo "cosign ${OPENALGO_COSIGN_VERSION} at ${OPENALGO_COSIGN}" >> "$LOG_FILE"
}

# Refuses (exits) unless <image>@<digest> carries the release workflow's
# keyless signature; with --skip-verify, warns and goes on.
verify_image() {
    local ref="$1"
    if [ "$SKIP_VERIFY" -eq 1 ]; then
        log_message "Signature of ${ref} NOT checked (--skip-verify)." "$RED"
        return 0
    fi
    [ -x "$OPENALGO_COSIGN" ] && [ "$(sha256sum "$OPENALGO_COSIGN" | cut -d' ' -f1)" = "$(cosign_sum)" ] \
        || die "The signature check cannot run (cosign is missing or changed), so ${ref} was not used. Nothing was changed."
    if ! "$OPENALGO_COSIGN" verify --certificate-identity-regexp "$OPENALGO_COSIGN_IDENTITY" \
        --certificate-oidc-issuer "$OPENALGO_COSIGN_ISSUER" "$ref" >> "$LOG_FILE" 2>&1; then
        die "The image ${ref} is not signed by the OpenAlgo release workflow, or its signature could not be checked, so it was not used. Nothing was changed. Details: ${LOG_FILE}."
    fi
    log_message "Image signature verified: ${ref}" "$GREEN"
}

# Refuses (exits) unless the signed image <ref> carries version <version>
# (OPENALGO_VERSION_LABEL): a version tag moved to another signed build of
# master is caught here. The label is part of the image's signed config.
check_image_version() {
    local ref="$1" version="$2" label
    [ "$SKIP_VERIFY" -eq 0 ] || return 0
    label=$(docker image inspect -f "{{ index .Config.Labels \"${OPENALGO_VERSION_LABEL}\" }}" "$ref" 2>/dev/null || true)
    [ "$label" = "$version" ] \
        || die "${ref} was published as version ${version} but is version ${label:-unknown}, so it was not used. Nothing was changed."
}

# Refuses (exits) unless the package file <deb> carries release.yml's
# keyless signature (<deb>.sigstore.json beside it) and, when <version> is
# given, is that version. With --skip-verify, warns and goes on.
verify_deb() {
    local deb="$1" version="${2:-}" bundle="${1}.sigstore.json" name
    name=$(basename "$deb")
    if [ "$SKIP_VERIFY" -eq 1 ]; then
        log_message "Signature of ${name} NOT checked (--skip-verify)." "$RED"
        return 0
    fi
    install_cosign
    [ -f "$bundle" ] \
        || die "${name} has no signature beside it (${name}.sigstore.json, from the same release), so it was not installed. Nothing was changed. To install it anyway: --skip-verify."
    if ! "$OPENALGO_COSIGN" verify-blob --bundle "$bundle" --certificate-identity-regexp "$OPENALGO_DEB_IDENTITY" \
        --certificate-oidc-issuer "$OPENALGO_COSIGN_ISSUER" "$deb" >> "$LOG_FILE" 2>&1; then
        die "${name} is not signed by the OpenAlgo release workflow, or its signature could not be checked, so it was not installed. Nothing was changed. Details: ${LOG_FILE}."
    fi
    if [ -n "$version" ] && [ "$(dpkg-deb -f "$deb" Version)" != "$version" ]; then
        die "${name} is version $(dpkg-deb -f "$deb" Version), not ${version}, so it was not installed. Nothing was changed."
    fi
    log_message "Package signature verified: ${name}" "$GREEN"
}

# <ref> pinned to its registry digest, for an image already on this host.
image_digest_ref() {
    local ref="$1" digest
    digest=$(docker image inspect -f '{{range .RepoDigests}}{{println .}}{{end}}' "$ref" 2>/dev/null \
        | sed -n "s|^${OPENALGO_IMAGE}@||p" | sed -n 1p || true)
    [ -n "$digest" ] && echo "${OPENALGO_IMAGE}@${digest}"
}

# Pulls <image>:<version>, checks its signature and prints it pinned by digest.
pull_image() {
    local version="$1" ref pinned
    ref="${OPENALGO_IMAGE}:${version}"
    docker pull -q "$ref" >/dev/null || check_status "Could not download ${ref}."
    pinned=$(image_digest_ref "$ref") || die "Could not read the digest of ${ref}."
    verify_image "$pinned"
    check_image_version "$pinned" "$version"
    echo "${ref}@${pinned#*@}"
}

# --image <ref>: an image already on this host. Used as is only with
# --skip-verify; otherwise it must be a pulled release image, and its
# digest is checked like a pulled one.
local_image() {
    local ref="$1" pinned tag
    docker image inspect "$ref" >/dev/null 2>&1 || die "There is no image ${ref} on this server."
    if [ "$SKIP_VERIFY" -eq 1 ]; then
        verify_image "$ref"
        echo "$ref"
        return 0
    fi
    pinned=$(image_digest_ref "$ref") \
        || die "${ref} was not pulled from ${OPENALGO_IMAGE}, so its signature cannot be checked. Nothing was changed. To use it anyway: --skip-verify."
    verify_image "$pinned"
    tag="${ref%@*}"
    tag="${tag##*:}"
    if [[ "$tag" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
        check_image_version "$pinned" "$tag"
    fi
    echo "$pinned"
}

# The image an instance ran before the one it runs now (update.sh writes
# it), which going back to the earlier version needs.
previous_image_file() {
    echo "${OPENALGO_DOCKER_ROOT}/${1}/.previous-image"
}

# <ref>'s ID on this host. By its digest when it has one: that names one
# image whatever became of the tag.
image_id() {
    local ref="$1"
    case "$ref" in *:*@*) ref="${ref%%[:@]*}@${ref##*@}" ;; esac
    docker image inspect -f '{{.Id}}' "$ref" 2>/dev/null
}

# Removes the images of earlier releases from this host, which otherwise
# stay for good and fill the disk. Only what the installers pulled: an image
# of OPENALGO_IMAGE with a release's tag or none. Kept: every image an
# instance's compose files name or any container uses, stopped ones
# included, and for each instance the one it ran before (for one updated
# before this was recorded, the newest of the rest). Never forced, so Docker
# refuses one in use besides; when it is not certain what is in use, none is
# removed. Nothing here fails an update.
remove_old_images() {
    local i ref refs id tags label keep=" " spare=0 olds="" removed=0
    for i in $(docker_instances); do
        refs=$(compose "$i" config --images 2>> "$LOG_FILE") || refs=""
        if [ -z "$refs" ]; then
            log_message "Old images were left alone: ${i}'s compose file could not be read." "$YELLOW"
            return 0
        fi
        for ref in $refs; do
            if ! id=$(image_id "$ref"); then
                log_message "Old images were left alone: the image of ${i} (${ref}) could not be found." "$YELLOW"
                return 0
            fi
            keep="${keep}${id} "
        done
        if ref=$(cat "$(previous_image_file "$i")" 2>/dev/null) && [ -n "$ref" ]; then
            id=$(image_id "$ref") && keep="${keep}${id} "
        else
            spare=1
        fi
    done
    refs=$(docker ps -aq --no-trunc) || return 0
    for ref in $refs; do
        id=$(docker inspect -f '{{.Image}}' "$ref" 2>/dev/null) && keep="${keep}${id} "
    done
    refs=$(docker image ls -q --no-trunc "$OPENALGO_IMAGE") || return 0
    for id in $refs; do
        # Listed once for each of its tags.
        case "${keep}${olds}" in *" ${id}"[[:space:]]*) continue ;; esac
        [ -n "$(image_digest_ref "$id")" ] || continue
        tags=$(docker image inspect -f '{{range .RepoTags}}{{println .}}{{end}}' "$id") || continue
        tags=$(grep -v '^$' <<< "$tags" | grep -Evx "${OPENALGO_IMAGE//./\\.}:[0-9]+\\.[0-9]+\\.[0-9]+") && continue
        label=$(docker image inspect -f "{{ index .Config.Labels \"${OPENALGO_VERSION_LABEL}\" }}" "$id") || continue
        [[ "$label" =~ ^[0-9A-Za-z.+-]+$ ]] || label=unknown
        olds="${olds}${label} ${id}"$'\n'
    done
    olds=$(grep . <<< "$olds" | sort -V) || return 0
    [ "$spare" -eq 0 ] || olds=$(sed '$d' <<< "$olds")
    while read -r label id; do
        [ -n "$id" ] || continue
        if docker image rm "$id" >> "$LOG_FILE" 2>&1; then
            removed=$((removed + 1))
            log_message "Removed the image of ${label}, which nothing here uses." "$NC"
        fi
    done <<< "$olds"
    [ "$removed" -eq 0 ] || log_message "Each instance's image and the one it ran before are kept." "$NC"
}

# The image line of an instance's compose file.
docker_image_of() {
    sed -n 's/^    image: //p' "${OPENALGO_DOCKER_ROOT}/${1}/docker-compose.yaml"
}

# A Docker instance's compose file from before the proxy secret (an
# earlier install): the secret's flag in the command, the secret given to
# the service and the secret's file, the reference compose file's lines.
# Returns 0 once the file has them, 1 (and says why) when it cannot.
upgrade_compose() {
    local instance="$1" file="${OPENALGO_DOCKER_ROOT}/${1}/docker-compose.yaml" new
    local flag='"--proxy-secret-file", "/run/secrets/proxy_secret"]'
    grep -qF -- "$flag" "$file" && return 0
    if grep -q '^secrets:' "$file"; then
        log_message "${file} has a secrets section of its own, so the proxy secret was not added. Add proxy_secret as in the reference docker-compose.yaml." "$RED"
        return 1
    fi
    new="${file}.new"
    sed -e 's|^\([[:space:]]*\)"--trusted-proxy", "\(172\.30\.[0-9]*\.1\)"\]$|\1"--trusted-proxy", "\2",\n\1"--proxy-secret-file", "/run/secrets/proxy_secret"]|' \
        -e 's|^    networks: \[openalgo\]$|&\n    secrets: [proxy_secret]|' "$file" > "$new"
    printf '\nsecrets:\n  proxy_secret:\n    file: ./proxy-secret\n' >> "$new"
    if ! grep -qF -- "$flag" "$new" || ! grep -q '^    secrets: \[proxy_secret\]$' "$new"; then
        rm -f "$new"
        log_message "${file} is not laid out as the installer wrote it, so the proxy secret was not added. Add it as in the reference docker-compose.yaml." "$RED"
        return 1
    fi
    chmod 0640 "$new"
    mv "$new" "$file"
    CHANGED=1
    log_message "${instance}: its compose file now passes the proxy secret." "$GREEN"
}

set_docker_image() {
    local file="${OPENALGO_DOCKER_ROOT}/${1}/docker-compose.yaml"
    sed -i "s|^    image: .*|    image: ${2}|" "$file"
}

# ---------------------------------------------------------------- releases

latest_version() {
    curl -fsSL -m 30 "https://api.github.com/repos/${OPENALGO_REPO}/releases/latest" \
        | jq -r '.tag_name' | sed 's/^v//'
}

# Downloads openalgo-server_<version>_<arch>.deb and its signature, checks
# it against the release's SHA256SUMS.txt and the release workflow's
# signature (verify_deb, fail closed); prints the file's path.
download_deb() {
    local version="$1" name dir base
    [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "\"${version}\" is not a release version."
    name="openalgo-server_${version}_${ARCH}.deb"
    dir="${OPENALGO_PACKAGE_CACHE}"
    base="https://github.com/${OPENALGO_REPO}/releases/download/v${version}"
    install -d -m 0755 "$dir"
    curl -fsSL -m 600 --retry 3 -o "${dir}/${name}.part" "${base}/${name}" \
        || check_status "Could not download ${name}."
    curl -fsSL -m 60 --retry 3 -o "${dir}/${name}.sigstore.json" "${base}/${name}.sigstore.json" \
        || [ "$SKIP_VERIFY" -eq 1 ] || check_status "Could not download the signature of ${name}."
    curl -fsSL -m 60 --retry 3 -o "${dir}/SHA256SUMS.txt" "${base}/SHA256SUMS.txt" \
        || check_status "Could not download the release's checksums."
    mv "${dir}/${name}.part" "${dir}/${name}"
    (cd "$dir" && grep -E "^[0-9a-f]{64}  ${name}\$" SHA256SUMS.txt | sha256sum -c --quiet -) \
        || check_status "${name} does not match the release's checksum. Nothing was installed."
    verify_deb "${dir}/${name}" "$version"
    echo "${dir}/${name}"
}

# The folder of a release's shared files (nginx, the compose file,
# openalgo-ctl and lib/common.sh), taken from its signed package
# (download_deb), for a host without the package (Docker). Extracted once
# per version into the package cache; prints the folder. One unpacked with
# --skip-verify is not used by a run that checks signatures.
release_files() {
    local version="${VERSION:-}" deb dir checked=verified
    [ -n "$version" ] || version=$(latest_version) || die "Could not ask GitHub for the latest release."
    [ "$SKIP_VERIFY" -eq 0 ] || checked=unverified
    dir="${OPENALGO_PACKAGE_CACHE}/files-${version}"
    if [ ! -f "${dir}/.complete" ] || { [ "$SKIP_VERIFY" -eq 0 ] && [ "$(cat "${dir}/.complete")" != verified ]; }; then
        deb=$(download_deb "$version") || exit 1
        rm -rf "$dir"
        install -d -m 0755 "$dir"
        dpkg-deb -x "$deb" "$dir" || check_status "Could not unpack ${deb}."
        echo "$checked" > "${dir}/.complete"
    fi
    echo "$dir"
}

installed_version() {
    dpkg-query -W -f='${Version}' openalgo-server 2>/dev/null || true
}

install_deb() {
    local file="$1"
    # A copy for rolling back later (update.sh).
    install -d -m 0755 "$OPENALGO_PACKAGE_CACHE"
    if [ "$(dirname "$(readlink -f "$file")")" != "$OPENALGO_PACKAGE_CACHE" ]; then
        cp "$file" "$OPENALGO_PACKAGE_CACHE/"
    fi
    DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600 install -y -q \
        --allow-downgrades "$(readlink -f "$file")" || check_status "Could not install $(basename "$file")."
}

# ---------------------------------------------------------------- files shipped beside the scripts

# Where a shared file is in the package: install/lib/common.sh and
# install/openalgo-ctl have their own places, the rest is under
# usr/share/openalgo-server.
package_path() {
    case "$1" in
        install/lib/common.sh) echo usr/share/openalgo-server/lib/common.sh ;;
        install/openalgo-ctl) echo usr/bin/openalgo-ctl ;;
        *) echo "usr/share/openalgo-server/$1" ;;
    esac
}

# The path of one of the server's shared files (nginx/...,
# docker-compose.yaml, install/...): beside this script in a checkout,
# installed by the package or by install-docker.sh, or taken from the
# release's signed package (release_files), never from the repository's
# moving branch. With "fresh", never the copy install-docker.sh installed:
# what replaces that copy comes from the checkout or this run's release.
shared_file() {
    local rel="$1" here candidate packaged installed="${OPENALGO_TOOLS}/${1#install/}"
    [ "${2:-}" != fresh ] || installed=""
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    packaged=$(package_path "$rel")
    for candidate in "${here}/../../${rel}" "${here}/../../../${rel}" "/${packaged}" "$installed"; do
        if [ -f "$candidate" ]; then
            echo "$candidate"
            return 0
        fi
    done
    candidate="$(release_files)/${packaged}" || exit 1
    [ -f "$candidate" ] || die "The release's package has no ${rel}."
    echo "$candidate"
}

# What a host without the package keeps of a release, as shared_file names
# it: openalgo-ctl and the files it, update.sh and change-domain.sh use.
OPENALGO_TOOL_FILES="install/lib/common.sh nginx/openalgo-http.conf nginx/openalgo-proxy.conf nginx/openalgo-default.conf
    nginx/openalgo-challenge.conf.template nginx/openalgo.conf.template docker-compose.yaml install/openalgo-ctl"

# Puts <file> at <path> with <mode>, whole or not at all: a full disk leaves
# the one that is there.
put_whole() {
    install -m "$3" "$1" "${2}.new" && mv -f "${2}.new" "$2" && return 0
    rm -f "${2}.new"
    return 1
}

# The release the fresh files are of: the checkout's beside this script, or
# this run's (release_files).
tools_release() {
    local cargo
    cargo="$(dirname "${BASH_SOURCE[0]}")/../../../src-tauri/Cargo.toml"
    if [ -f "$cargo" ]; then
        sed -n 's/^version = "\(.*\)"$/\1/p' "$cargo" | sed -n 1p
    else
        echo "${VERSION:-$(latest_version)}"
    fi
}

# The path of each of OPENALGO_TOOL_FILES as this run's release has it, one
# per line, downloaded and checked if need be. Fails, nothing changed, when
# one cannot be had.
fresh_tools() {
    local rel src
    for rel in $OPENALGO_TOOL_FILES; do
        src=$(shared_file "$rel" fresh) || return 1
        [ -s "$src" ] || die "The release's ${rel} is empty, so it was not used."
        echo "$src"
    done
}

# openalgo-ctl and the files it and the scripts use, on a host without the
# native package: this run's release, every run, never an older one. They
# come "fresh" (shared_file), since a second run works from the common.sh
# the first one put here. Each file is replaced whole (a rename, so a
# running openalgo-ctl keeps the one it started from), and when one cannot
# be written the earlier ones go back.
install_tools() {
    local release have rel src dest mode saved failed="" list files=() i=0 plain='^[0-9]+\.[0-9]+\.[0-9]+$'
    if [ -x "$OPENALGO_PACKAGE_CTL" ]; then
        # The package has its own; copies from before it was installed
        # would be found first and stay at their version. Not while this
        # run works from them, the package being older.
        case "${BASH_SOURCE[0]}" in
            "$OPENALGO_TOOLS"/*) ;;
            *) rm -rf "$OPENALGO_TOOLS" "$OPENALGO_TOOLS_CTL" ;;
        esac
        return 0
    fi
    release=$(tools_release)
    have=$(cat "${OPENALGO_TOOLS}/version" 2>/dev/null) || have=""
    if [[ "$have" =~ $plain ]] && [[ "$release" =~ $plain ]] \
        && [ "$(printf '%s\n' "$have" "$release" | sort -V | tail -n 1)" != "$release" ]; then
        log_message "openalgo-ctl and its files stay at ${have}, newer than ${release}." "$NC"
        return 0
    fi
    list=$(fresh_tools) || exit 1
    mapfile -t files <<< "$list"
    rm -rf "$OPENALGO_TOOLS"/.before.*
    install -d -m 0755 "$OPENALGO_TOOLS" "${OPENALGO_TOOLS}/lib" "${OPENALGO_TOOLS}/nginx"
    saved=$(mktemp -d "${OPENALGO_TOOLS}/.before.XXXXXX") || die "Could not write to ${OPENALGO_TOOLS} (is the disk full?), so openalgo-ctl and its files stay as they were."
    for rel in $OPENALGO_TOOL_FILES; do
        src="${files[$i]}"
        i=$((i + 1))
        dest=$(tool_path "$rel")
        if [ -f "$dest" ]; then
            cmp -s "$src" "$dest" && continue
            cp -p "$dest" "${saved}/${dest##*/}" || { failed="$dest"; break; }
        fi
        mode=0644
        [ "$rel" != install/openalgo-ctl ] || mode=0755
        put_whole "$src" "$dest" "$mode" || { failed="$dest"; break; }
        CHANGED=1
    done
    if [ -n "$failed" ]; then
        for rel in $OPENALGO_TOOL_FILES; do
            dest=$(tool_path "$rel")
            [ ! -f "${saved}/${dest##*/}" ] || mv -f "${saved}/${dest##*/}" "$dest" || true
        done
        rm -rf "$saved"
        die "Could not write ${failed} (is the disk full?), so openalgo-ctl and its files stay as they were."
    fi
    rm -rf "$saved"
    printf '%s\n' "$release" > "${OPENALGO_TOOLS}/version" || rm -f "${OPENALGO_TOOLS}/version"
}

# Where install_tools keeps one of OPENALGO_TOOL_FILES.
tool_path() {
    case "$1" in
        install/openalgo-ctl) echo "$OPENALGO_TOOLS_CTL" ;;
        *) echo "${OPENALGO_TOOLS}/${1#install/}" ;;
    esac
}

# The unpacked packages of other releases than <version>, and the packages
# themselves, on a host without the package: nothing goes back to them there.
prune_release_files() {
    local version="$1" f
    [ ! -x "$OPENALGO_PACKAGE_CTL" ] || return 0
    for f in "$OPENALGO_PACKAGE_CACHE"/files-* "$OPENALGO_PACKAGE_CACHE"/openalgo-server_*; do
        case "$f" in *"/files-${version}") continue ;; esac
        [ ! -e "$f" ] || rm -rf -- "$f"
    done
}

# ---------------------------------------------------------------- nginx and TLS

NGINX_AVAILABLE=/etc/nginx/sites-available
NGINX_ENABLED=/etc/nginx/sites-enabled

render() {
    sed -e "s|@DOMAIN@|${DOMAIN:?}|g" -e "s|@INSTANCE@|${INSTANCE:?}|g" \
        -e "s|@HTTP_PORT@|${HTTP_PORT:-}|g" -e "s|@WS_PORT@|${WS_PORT:-}|g" \
        -e "s|@CERT@|${TLS_CERT:-}|g" -e "s|@KEY@|${TLS_KEY:-}|g" \
        -e "s|@HTTP2_LISTEN@|${NGINX_HTTP2_LISTEN:-}|g" -e "s|@HTTP2_DIRECTIVE@|${NGINX_HTTP2_DIRECTIVE:-}|g" \
        -e "s|@OCSP@|${TLS_OCSP:-}|g" "$1"
}

# How this nginx turns on HTTP/2 (web 517340b83): nginx 1.25.1 moved it from
# a parameter of `listen` to its own `http2 on;` and warns about the old
# form on every test, while older releases (Ubuntu 22.04's 1.18, Debian
# 12's 1.22, Ubuntu 24.04's 1.24) refuse the new one.
nginx_http2_form() {
    local version
    version=$(nginx -v 2>&1 | sed -n 's#.*nginx/\([0-9][0-9.]*\).*#\1#p')
    if [ -n "$version" ] && [ "$(printf '%s\n' 1.25.1 "$version" | sort -V | sed -n 1p)" = 1.25.1 ]; then
        NGINX_HTTP2_LISTEN=""
        NGINX_HTTP2_DIRECTIVE="http2 on;"
    else
        NGINX_HTTP2_LISTEN=" http2"
        NGINX_HTTP2_DIRECTIVE="# HTTP/2 is on the listen lines: this nginx (${version:-unknown}) is older than 1.25.1."
    fi
}

# OCSP stapling as the web's sites have it, for a certificate that names an
# OCSP responder. Let's Encrypt's certificates name none since 2025, and
# nginx warns on every test about stapling one of them, so theirs get a
# comment instead.
tls_ocsp_lines() {
    local cert="$1" chain
    chain="$(dirname "$cert")/chain.pem"
    if [ -f "$cert" ] && [ -n "$(openssl x509 -in "$cert" -noout -ocsp_uri 2>/dev/null)" ]; then
        TLS_OCSP="ssl_stapling on; ssl_stapling_verify on;"
        [ ! -f "$chain" ] || TLS_OCSP="${TLS_OCSP} ssl_trusted_certificate ${chain};"
    else
        TLS_OCSP="# No OCSP stapling: this certificate names no OCSP responder (Let's Encrypt's do not, since 2025)."
    fi
}

# Puts <content file> at <path> and reloads nginx; a file that cannot be
# written or a failed `nginx -t` puts the old one back. Returns 1 when
# nothing changed. Callers run it under `||`, where set -e is off, so every
# step says what its failure does.
install_nginx_file() {
    local src="$1" dest="$2" link="${3:-}" backup="" new_link=0
    if [ -f "$dest" ] && cmp -s "$src" "$dest" && { [ -z "$link" ] || [ -L "$link" ]; }; then
        return 1
    fi
    if [ -f "$dest" ]; then
        backup="${dest}.bak.$(date +%Y%m%d_%H%M%S)"
        cp -p "$dest" "$backup" || { rm -f "$backup"; die "Could not copy ${dest} before changing it (is the disk full?), so it was left as it is."; }
    fi
    if ! install -m 0644 "$src" "$dest"; then
        if [ -n "$backup" ]; then mv "$backup" "$dest"; else rm -f "$dest"; fi
        die "Could not write ${dest} (is the disk full?), so the old one was kept."
    fi
    # The site is enabled before the test and the reload, so both see it.
    if [ -n "$link" ] && [ ! -L "$link" ]; then
        ln -s "$dest" "$link"
        new_link=1
    fi
    if ! nginx -t >> "$LOG_FILE" 2>&1; then
        if [ -n "$backup" ]; then mv "$backup" "$dest"; else rm -f "$dest"; fi
        [ "$new_link" -eq 0 ] || rm -f "$link"
        die "nginx refused the new ${dest} (nginx -t), so the old one was kept. See ${LOG_FILE}."
    fi
    systemctl reload nginx 2>/dev/null || systemctl restart nginx || check_status "nginx did not reload."
    return 0
}

# Port 80 or 443 held by anything but nginx (another web server, a panel)
# would leave nginx unable to listen: say which. The installers ask first
# thing, before they change anything, and again before nginx is set up, for
# a program that took the port meanwhile.
check_web_ports() {
    local port holders
    for port in 80 443; do
        holders=$(ss -H -ltnp "( sport = :${port} )" 2>/dev/null | grep -o 'users:(("[^"]*"' | cut -d'"' -f2 | sort -u | grep -vx nginx || true)
        [ -z "$holders" ] || die "Port ${port} is already in use by ${holders//$'\n'/, }, and nginx needs it for OpenAlgo's site. Stop or remove that program and run the installer again."
    done
}

# The files every OpenAlgo site shares: the request limits, the log format
# and the error answers' headers (conf.d), and the proxy snippet. Rewritten
# from this version's copies, so a site written from this version's
# template finds what it uses. Both or neither: the ones there go back when
# nginx refuses the new ones. The caller reloads nginx.
NGINX_ETC=/etc/nginx
install_nginx_shared() {
    local http proxy saved good=1 dest
    local http_dest="${NGINX_ETC}/conf.d/openalgo.conf" proxy_dest="${NGINX_ETC}/snippets/openalgo-proxy.conf"
    http=$(shared_file nginx/openalgo-http.conf) || exit 1
    proxy=$(shared_file nginx/openalgo-proxy.conf) || exit 1
    cmp -s "$http" "$http_dest" && cmp -s "$proxy" "$proxy_dest" && return 0
    install -d -m 0755 "${NGINX_ETC}/snippets" "${NGINX_ETC}/conf.d"
    # Beside them, so putting them back is a rename, which a full disk allows.
    saved=$(mktemp -d "${NGINX_ETC}/.openalgo-before.XXXXXX") || die "Could not write to ${NGINX_ETC} (is the disk full?), so nginx's settings were left as they are."
    for dest in "$http_dest" "$proxy_dest"; do
        [ ! -f "$dest" ] || cp -p "$dest" "${saved}/${dest##*/}" \
            || { rm -rf "$saved"; die "Could not copy ${dest} before changing it (is the disk full?), so it was left as it is."; }
    done
    put_whole "$http" "$http_dest" 0644 && put_whole "$proxy" "$proxy_dest" 0644 \
        && nginx -t >> "$LOG_FILE" 2>&1 || good=0
    if [ "$good" -eq 0 ]; then
        for dest in "$http_dest" "$proxy_dest"; do
            if [ -f "${saved}/${dest##*/}" ]; then mv -f "${saved}/${dest##*/}" "$dest"; else rm -f "$dest"; fi
        done
        rm -rf "$saved"
        die "The settings nginx's OpenAlgo sites share could not be written, or nginx refused them (nginx -t), so the earlier ones were put back. See ${LOG_FILE}."
    fi
    rm -rf "$saved"
    CHANGED=1
}

# The secret nginx proves itself to <instance> with (docs/server-build.md,
# W5): 64 random hex digits in /etc/openalgo/proxy/<instance>.secret, and
# the nginx line that sends it, both readable by root only. A native
# instance gets the secret as a systemd credential; a Docker instance
# (<kind> docker) reads a copy in its folder, owned by the image's user.
# An existing secret is kept. The secret is never printed or logged.
ensure_proxy_secret() {
    local instance="$1" kind="$2" dir="$OPENALGO_PROXY_DIR" secret tmp copy
    install -d -m 0700 -o root -g root "$dir"
    if [ ! -s "${dir}/${instance}.secret" ]; then
        tmp=$(mktemp "${dir}/.${instance}.XXXXXX")
        od -An -tx1 -N32 /dev/urandom | tr -d ' \n' > "$tmp"
        printf '\n' >> "$tmp"
        chmod 0600 "$tmp"
        mv "$tmp" "${dir}/${instance}.secret"
        CHANGED=1
    fi
    chmod 0600 "${dir}/${instance}.secret"
    secret=$(tr -d '[:space:]' < "${dir}/${instance}.secret")
    [[ "$secret" =~ ^[0-9a-f]{64}$ ]] \
        || die "${dir}/${instance}.secret is not a secret OpenAlgo wrote (64 hex digits). Delete it and run this again to make a new one."
    tmp=$(mktemp "${dir}/.${instance}.XXXXXX")
    printf '# Written by the OpenAlgo installers: proves this nginx to instance %s.\nproxy_set_header %s "%s";\n' \
        "$instance" "$OPENALGO_PROXY_HEADER" "$secret" > "$tmp"
    chmod 0600 "$tmp"
    if cmp -s "$tmp" "${dir}/${instance}.nginx"; then
        rm -f "$tmp"
    else
        mv "$tmp" "${dir}/${instance}.nginx"
        CHANGED=1
    fi
    if [ "$kind" = docker ]; then
        copy="${OPENALGO_DOCKER_ROOT}/${instance}/proxy-secret"
        if ! cmp -s "${dir}/${instance}.secret" "$copy" 2>/dev/null \
            || [ "$(stat -c '%a %u' "$copy")" != "400 ${OPENALGO_IMAGE_UID}" ]; then
            install -m 0400 -o "$OPENALGO_IMAGE_UID" -g "$OPENALGO_IMAGE_UID" "${dir}/${instance}.secret" "$copy"
            CHANGED=1
        fi
    fi
}

# A site written before the proxy secret: the line that sends it after each
# include of the proxy snippet, and the error answers' own CSP and COOP
# (nginx's 413, 429, 502 and 504) after its Permissions-Policy; before
# 1.0.15, the place for Cloudflare's addresses (cloudflare_file). Returns 1
# when the site already has them all (or there is no site).
upgrade_site() {
    local instance="$1" site="${NGINX_AVAILABLE}/openalgo-${1}" out rc=0
    [ -f "$site" ] || return 1
    out=$(mktemp)
    cp "$site" "$out"
    if ! grep -qF "include ${OPENALGO_PROXY_DIR}/${instance}.nginx;" "$out"; then
        sed -i "s|^\([[:space:]]*\)include snippets/openalgo-proxy.conf;\$|&\n\1include ${OPENALGO_PROXY_DIR}/${instance}.nginx;|" "$out"
    fi
    if ! grep -qF 'openalgo_csp_fallback' "$out"; then
        # shellcheck disable=SC2016 # nginx's variables, not the shell's
        sed -i 's|^\([[:space:]]*\)add_header Permissions-Policy .*always;$|&\n\1add_header Content-Security-Policy $openalgo_csp_fallback always;\n\1add_header Cross-Origin-Opener-Policy $openalgo_coop_fallback always;|' "$out"
    fi
    if ! grep -qF "include $(cloudflare_include "$instance");" "$out"; then
        sed -i "s|^\([[:space:]]*\)limit_conn_status 429;\$|&\n\1include $(cloudflare_include "$instance");|" "$out"
    fi
    install_nginx_file "$out" "$site" || rc=$?
    rm -f "$out"
    return "$rc"
}

# Once per host: request limits, the proxy snippet, and the site that closes
# connections for every other name.
setup_nginx_common() {
    local tmp
    check_web_ports
    install -d -m 0755 "${OPENALGO_CONF_DIR}" "${OPENALGO_CONF_DIR}/tls" /etc/nginx/snippets
    if [ ! -f "${OPENALGO_CONF_DIR}/tls/default.key" ]; then
        openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=invalid" \
            -keyout "${OPENALGO_CONF_DIR}/tls/default.key" -out "${OPENALGO_CONF_DIR}/tls/default.crt" \
            >> "$LOG_FILE" 2>&1 || check_status "Could not make the fallback certificate."
        chmod 0600 "${OPENALGO_CONF_DIR}/tls/default.key"
    fi
    rm -f "${NGINX_ENABLED}/default"
    install_nginx_shared
    tmp=$(shared_file nginx/openalgo-default.conf)
    install_nginx_file "$tmp" "${NGINX_AVAILABLE}/openalgo-default" "${NGINX_ENABLED}/openalgo-default" || true
    systemctl enable --now nginx >> "$LOG_FILE" 2>&1 || check_status "nginx did not start."
    nginx -t >> "$LOG_FILE" 2>&1 || die "nginx refused its configuration (nginx -t). See ${LOG_FILE}."
    systemctl reload nginx || check_status "nginx did not reload."
}

# Writes a site from <template> as sites-available/<name> (default
# openalgo-<instance>), with DOMAIN, INSTANCE, HTTP_PORT, WS_PORT, TLS_CERT
# and TLS_KEY filled in. Returns 1 when it was already so.
write_site() {
    local template="$1" name="${2:-openalgo-${INSTANCE:?}}" out rc=0
    out=$(mktemp)
    render "$(shared_file "nginx/${template}")" > "$out" && [ -s "$out" ] \
        || die "Could not write the nginx site ${name} (is the disk full?). Nothing of nginx was changed."
    install_nginx_file "$out" "${NGINX_AVAILABLE}/${name}" "${NGINX_ENABLED}/${name}" || rc=$?
    rm -f "$out"
    return "$rc"
}

remove_site() {
    rm -f "${NGINX_ENABLED}/${1}" "${NGINX_AVAILABLE}/${1}"
    nginx -t >> "$LOG_FILE" 2>&1 && systemctl reload nginx
}

# The site obtain_certificate answers Let's Encrypt's challenge from, left by
# a run that was cut short: it would answer the domain's HTTP requests in
# place of the instance's own site.
drop_challenge_site() {
    [ ! -e "${NGINX_AVAILABLE}/openalgo-challenge-${1}" ] || remove_site "openalgo-challenge-${1}" || true
}

# Sets TLS_CERT and TLS_KEY for DOMAIN: Let's Encrypt through certbot, or
# with --no-tls (CI) a self-signed certificate.
obtain_certificate() {
    local email="$1" no_tls="$2"
    if [ "$no_tls" -eq 1 ]; then
        TLS_CERT="${OPENALGO_CONF_DIR}/tls/${DOMAIN}.crt"
        TLS_KEY="${OPENALGO_CONF_DIR}/tls/${DOMAIN}.key"
        if [ ! -f "$TLS_KEY" ]; then
            openssl req -x509 -newkey rsa:2048 -nodes -days 365 -subj "/CN=${DOMAIN}" \
                -addext "subjectAltName=DNS:${DOMAIN}" -keyout "$TLS_KEY" -out "$TLS_CERT" \
                >> "$LOG_FILE" 2>&1 || check_status "Could not make a self-signed certificate."
            chmod 0600 "$TLS_KEY"
        fi
        log_message "Using a self-signed certificate for ${DOMAIN} (--no-tls)." "$YELLOW"
        return 0
    fi
    TLS_CERT="/etc/letsencrypt/live/${DOMAIN}/fullchain.pem"
    TLS_KEY="/etc/letsencrypt/live/${DOMAIN}/privkey.pem"
    if [ -f "$TLS_CERT" ]; then
        log_message "Certificate for ${DOMAIN}: already there." "$GREEN"
        drop_challenge_site "${INSTANCE:?}"
        return 0
    fi
    # A site of its own for the challenge, so an instance's live site (when
    # changing its domain) is untouched whatever certbot does.
    write_site openalgo-challenge.conf.template "openalgo-challenge-${INSTANCE:?}" || true
    log_message "\nGetting a certificate for ${DOMAIN} from Let's Encrypt..." "$BLUE"
    if ! certbot certonly --nginx -d "$DOMAIN" --non-interactive --agree-tos --email "$email" \
        --deploy-hook "systemctl reload nginx" >> "$LOG_FILE" 2>&1; then
        remove_site "openalgo-challenge-${INSTANCE}"
        die "Let's Encrypt did not issue a certificate for ${DOMAIN}. Check that the domain's DNS points at this server and that ports 80 and 443 are open to the internet (this server's firewall lets them in; check your provider's firewall or security group too). The steps before this one are done and stay in place (see the log); OpenAlgo was not started on ${DOMAIN}. Once that is fixed, run the same command again: it carries on from here. Details: ${LOG_FILE}."
    fi
    remove_site "openalgo-challenge-${INSTANCE}"
}

# ---------------------------------------------------------------- firewall and SSH

# sshd's effective settings (`sshd -T`, as root), or nothing without sshd.
# It needs /run/sshd, which socket-activated SSH (Ubuntu 24.04) makes only
# once a login starts.
sshd_settings() {
    command -v sshd >/dev/null 2>&1 || return 0
    [ -d /run/sshd ] || install -d -m 0755 /run/sshd
    sshd -T 2>/dev/null || true
}

# The addresses systemd listens on for SSH while ssh.socket is on (Ubuntu
# 22.10 and newer), as sshd's own `listenaddress` lines: the port can be set
# there and nowhere in sshd's settings.
ssh_socket_settings() {
    systemctl is-active --quiet ssh.socket 2>/dev/null || return 0
    systemctl show ssh.socket -p Listen --value 2>/dev/null \
        | awk '$2 == "(Stream)" {print "listenaddress", $1}' || true
}

# The ports in sshd settings on standard input, each a whole number from 1
# to 65535: `port`, and the port of a `listenaddress` (0.0.0.0:2222,
# [::]:2222) other than loopback. Only SSH's own settings open a port: never
# the name a listening process gives itself, which any local program can
# choose.
valid_ssh_ports() {
    awk '
        $1 == "port" { print $2 }
        $1 == "listenaddress" && $2 !~ /^(127\.|localhost:)/ && index($2, "[::1]") != 1 {
            n = split($2, part, ":")
            # An IPv6 address has a port only after its closing bracket.
            if (n == 2 || (n > 2 && part[n - 1] ~ /\]$/)) print part[n]
        }
    ' | awk '/^[0-9]+$/ && $1 + 0 >= 1 && $1 + 0 <= 65535 {print $1 + 0}' | sort -un
}

# The ports SSH listens on, so a server moved off port 22 keeps its way in
# when the firewall closes (22 is always let in as well).
ssh_ports() {
    { sshd_settings; ssh_socket_settings; } | valid_ssh_ports
}

# Before any certificate is asked for: Let's Encrypt reaches this server on
# port 80, and a VPS image often has ufw on with only SSH let in. SSH is
# allowed before ufw is turned on, so the session running this stays.
setup_firewall() {
    local port
    log_message "\nFirewall: only SSH, HTTP and HTTPS in..." "$BLUE"
    {
        ufw default deny incoming
        ufw default allow outgoing
        ufw allow OpenSSH || ufw allow 22/tcp
        for port in $(ssh_ports); do
            [ "$port" = 22 ] || ufw allow "${port}/tcp"
        done
        ufw allow 'Nginx Full'
        ufw --force enable
    } >> "$LOG_FILE" 2>&1 || check_status "Could not set up the firewall (ufw)."
}

# For a server already set up (change-domain.sh): when ufw is on, let HTTP,
# HTTPS and SSH in before a certificate is asked for. The firewall is
# otherwise left as the trader has it, off included.
open_web_ports() {
    local port status
    status=$(ufw status 2>/dev/null) || return 0
    grep -q '^Status: active' <<< "$status" || return 0
    log_message "\nFirewall: letting in HTTP and HTTPS for the certificate..." "$BLUE"
    {
        ufw allow OpenSSH || ufw allow 22/tcp
        for port in $(ssh_ports); do
            [ "$port" = 22 ] || ufw allow "${port}/tcp"
        done
        ufw allow 'Nginx Full'
    } >> "$LOG_FILE" 2>&1 || check_status "Could not let HTTP and HTTPS in through the firewall (ufw)."
}

# The address of the SSH session running this installer, or nothing (the
# web's fail2ban_ssh_client_ip). sudo drops SSH_CLIENT and SSH_CONNECTION,
# so the terminal's login record is read too (`who` fails without a
# terminal); a multiplexer or a local console leaves text that is not an
# address there ("tmux(12345).%0", ":0"), which is not used.
ssh_client_address() {
    local ip="${SSH_CLIENT:-}"
    ip="${ip:-${SSH_CONNECTION:-}}"
    ip="${ip%% *}"
    [ -n "$ip" ] || ip=$(who -m 2>/dev/null | sed -n 's/.*(\([^)]*\)).*/\1/p' | sed -n 1p) || true
    # The [2001:db8::1] and fe80::1%eth0 forms.
    ip="${ip#\[}"
    ip="${ip%\]}"
    ip="${ip%%\%*}"
    if [ -n "$ip" ] && python3 -c 'import ipaddress, sys; ipaddress.ip_address(sys.argv[1])' "$ip" 2>/dev/null; then
        printf '%s' "$ip"
    fi
}

# A wrong password or authenticator code at OpenAlgo's sign-in, read from
# the access log every OpenAlgo site writes (log_format openalgo_noquery).
# Only 401, the answer to a guess the app checked: a page on another site
# can make the trader's own browser cause 403 (refused before any check,
# security review S-02) and 429, and counting those would let any web page
# get the trader banned. fail2ban cuts the time out of the line, leaving
# "[]".
signin_filter() {
    cat <<'EOF'
# Written by the OpenAlgo installer (server/install/lib/common.sh); running it
# again rewrites this file.
[Definition]
failregex = ^<HOST> - \S+ \[[^\]]*\] "POST /auth/login(?:/totp)? HTTP/[0-9.]+" 401\s
ignoreregex =
EOF
}

# Cloudflare's published proxy ranges (https://www.cloudflare.com/ips/).
# Through its proxy nginx sees these addresses, never the visitor's, unless
# nginx is set to read the visitor from Cloudflare's header (real_ip).
OPENALGO_CLOUDFLARE_RANGES="173.245.48.0/20 103.21.244.0/22 103.22.200.0/22 103.31.4.0/22 141.101.64.0/18 108.162.192.0/18 190.93.240.0/20 188.114.96.0/20 197.234.240.0/22 198.41.128.0/17 162.158.0.0/15 104.16.0.0/13 104.24.0.0/14 172.64.0.0/13 131.0.72.0/22 2400:cb00::/32 2606:4700::/32 2803:f800::/32 2405:b500::/32 2405:8100::/32 2a06:98c0::/29 2c0f:f248::/32"

# Where <instance>'s site reads the visitor's address from when it is
# behind Cloudflare's proxy: a file only cloudflare_on writes, included by
# that site alone, as a pattern (nginx starts without the file).
cloudflare_file() {
    echo "${OPENALGO_PROXY_DIR}/${1}.cloudflare"
}

cloudflare_include() {
    echo "${OPENALGO_PROXY_DIR}/${1}.cloudflar[e]"
}

# The networks in Cloudflare's list (its API's answer, on standard input),
# on one line. Fails on anything that is not such a list: no IPv4 or no
# IPv6 network, a network that is not one, is private or is far wider than
# any of Cloudflare's, or a list with less than half of the networks known
# to be Cloudflare's. Whoever is on this list can name any visitor.
cloudflare_networks() {
    # shellcheck disable=SC2086 # one argument per range
    python3 -c 'import ipaddress, json, sys
known = {ipaddress.ip_network(n) for n in sys.argv[1:]}
own = [ipaddress.ip_network(n) for n in ("0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8",
    "169.254.0.0/16", "172.16.0.0/12", "192.168.0.0/16", "224.0.0.0/3", "::/8", "fc00::/6", "ff00::/8")]
try:
    said = json.load(sys.stdin)["result"]
    v4 = [ipaddress.IPv4Network(str(n)) for n in said["ipv4_cidrs"]]
    v6 = [ipaddress.IPv6Network(str(n)) for n in said["ipv6_cidrs"]]
except (KeyError, TypeError, ValueError):
    sys.exit(1)
nets = v4 + v6
if not v4 or not v6 or len(nets) > 100 or 2 * len(known.intersection(nets)) < len(known):
    sys.exit(1)
for n in nets:
    if n.prefixlen < (12 if n.version == 4 else 28) or any(n.version == o.version and n.overlaps(o) for o in own):
        sys.exit(1)
print(*nets)' $OPENALGO_CLOUDFLARE_RANGES 2>> "$LOG_FILE"
}

# Cloudflare's networks as it publishes them now, on one line. Nothing when
# its list cannot be read or is not one (cloudflare_networks).
cloudflare_published() {
    local networks
    networks=$(curl -fsS -m 20 --retry 2 --proto '=https' https://api.cloudflare.com/client/v4/ips 2>> "$LOG_FILE" | cloudflare_networks) || return 0
    printf '%s' "$networks"
}

# Has <instance>'s nginx site take the visitor's address from Cloudflare
# (CF-Connecting-IP) on a request from one of Cloudflare's addresses, which
# it publishes; from any other address the header is ignored. Run again it
# brings those addresses up to date, in the sign-in jail too. A list that
# cannot be read, or is not one (cloudflare_networks), changes nothing where
# one is in place; the first time, OpenAlgo's own copy of the list is used.
cloudflare_on() {
    local instance="$1" file published networks out rc=0 n
    file=$(cloudflare_file "$instance")
    published=$(cloudflare_published)
    networks="$published"
    if [ -z "$networks" ]; then
        if [ -f "$file" ]; then
            log_message "${instance}: Cloudflare's list of its addresses could not be read, so the one in place stays." "$YELLOW"
            return 0
        fi
        log_message "Cloudflare's list of its addresses could not be read, so OpenAlgo's copy of it is used; update.sh brings it up to date." "$YELLOW"
        networks="$OPENALGO_CLOUDFLARE_RANGES"
    fi
    upgrade_site "$instance" || true
    grep -qF "include $(cloudflare_include "$instance");" "${NGINX_AVAILABLE}/openalgo-${instance}" \
        || die "${instance}'s nginx site was changed by hand, so nothing was. Add this line to its server block for port 443 (${NGINX_AVAILABLE}/openalgo-${instance}) and run this again: include $(cloudflare_include "$instance");"
    out=$(mktemp)
    {
        printf '# Written by openalgo-ctl; edit nothing here. Up to date again: sudo openalgo-ctl cloudflare on %s\n' "$instance"
        printf "# On a request from one of Cloudflare's addresses, the visitor is whom Cloudflare names.\n"
        for n in $networks; do printf 'set_real_ip_from %s;\n' "$n"; done
        printf 'real_ip_header CF-Connecting-IP;\nreal_ip_recursive off;\n'
    } > "$out" || die "Could not write a temporary file (is the disk full?), so nothing was changed."
    # Returns 1 when it was already so; a list nginx refuses is taken back.
    install_nginx_file "$out" "$file" || rc=$?
    rm -f "$out" "$file".bak.*
    [ "$rc" -ne 0 ] || CHANGED=1
    log_message "${instance}: the visitor's address comes from Cloudflare, on requests from its $(wc -w <<< "$networks") networks only." "$GREEN"
    # OpenAlgo's own copy never takes the place of a list the jail has.
    signin_jail_cloudflare "$published"
}

# <instance> no longer behind Cloudflare's proxy: nginx counts whoever
# connects, as from the start.
cloudflare_off() {
    local instance="$1" file
    file=$(cloudflare_file "$instance")
    if [ ! -f "$file" ]; then
        log_message "${instance}: Cloudflare is not on." "$NC"
        return 0
    fi
    mv "$file" "${file}.off" || die "Could not remove ${file}, so nothing was changed."
    if ! nginx -t >> "$LOG_FILE" 2>&1; then
        mv "${file}.off" "$file"
        die "nginx refuses its settings (see: sudo nginx -t). Fix that first; nothing was changed."
    fi
    systemctl reload nginx || systemctl restart nginx || check_status "nginx did not reload."
    rm -f "${file}.off"
    log_message "${instance}: Cloudflare is off; nginx counts the address each request comes from." "$GREEN"
}

# What nginx reads the visitor from, set against how <domain> reaches this
# server: a line for the trader when the two do not fit. On without the
# proxy is not safe: anyone with a Cloudflare account can send requests from
# Cloudflare's addresses (a Worker) that name any visitor they like. Only its
# proxy sets that name itself.
cloudflare_note() {
    local instance="$1" domain="$2" route
    route=$(domain_route "$domain")
    if [ -f "$(cloudflare_file "$instance")" ]; then
        case "$route" in
            direct) log_message "NOT SAFE: Cloudflare is on for ${instance}, but ${domain} does not go through Cloudflare's proxy (its record is DNS only). A stranger can now choose the address OpenAlgo counts for them, so request limits do not hold them, and they can use up the sign-in attempts of your address. Turn it off now: sudo openalgo-ctl cloudflare off ${instance}" "$RED" ;;
            unknown) log_message "Cloudflare is on for ${instance}, and this server cannot see whether ${domain} goes through Cloudflare's proxy (${OPENALGO_HOSTS_FILE} here answers for the name, or DNS does not). If its record is DNS only, a stranger can choose the address OpenAlgo counts for them; then turn it off: sudo openalgo-ctl cloudflare off ${instance}" "$YELLOW" ;;
        esac
    elif [ "$route" = proxied ] \
        && ! grep -rEiqs '^[[:space:]]*real_ip_header[[:space:]]+CF-Connecting-IP[[:space:]]*;' "${NGINX_ETC}/nginx.conf" "${NGINX_ETC}/conf.d" "${NGINX_AVAILABLE}/openalgo-${instance}"; then
        log_message "${domain} goes through Cloudflare's proxy, so request limits, sign-in attempts and bans count Cloudflare's addresses, not your visitors'. To count your visitors: sudo openalgo-ctl cloudflare on ${instance}" "$YELLOW"
    fi
}

# Stops unless <domain> goes through Cloudflare's proxy, which is when
# Cloudflare may say who the visitor is (cloudflare_note). Where this server
# cannot see it, the trader says so.
require_cloudflare_proxy() {
    local instance="$1" domain="$2" on=""
    [ ! -f "$(cloudflare_file "$instance")" ] || on=" It is on already, which is not safe now: sudo openalgo-ctl cloudflare off ${instance}"
    case "$(domain_route "$domain")" in
        proxied) ;;
        direct) die "${domain} does not go through Cloudflare's proxy (its record is DNS only), and with this on a stranger could then choose the address OpenAlgo counts for them. Nothing was changed.${on} To use Cloudflare's proxy, first set the record to Proxied (orange cloud) in Cloudflare, wait about five minutes, then run this again." ;;
        *) ask_yes_no "This server cannot see whether ${domain} goes through Cloudflare's proxy (${OPENALGO_HOSTS_FILE} here answers for the name, or DNS does not). Does Cloudflare show its record as Proxied (orange cloud)?" n \
            || die "Nothing was changed.${on} Turn this on only while the record of ${domain} is Proxied (orange cloud) in Cloudflare: with DNS only, a stranger could choose the address OpenAlgo counts for them." ;;
    esac
}

# Whether <address> is in one of the networks that follow it.
address_in_ranges() {
    python3 -c 'import ipaddress, sys
a = ipaddress.ip_address(sys.argv[1])
sys.exit(0 if any(a in ipaddress.ip_network(n) for n in sys.argv[2:]) else 1)' "$@" 2>/dev/null
}

# Whether <domain>'s DNS answers with a Cloudflare address (its proxy, the
# orange cloud).
domain_behind_cloudflare() {
    local address
    for address in $(getent ahosts "$1" 2>/dev/null | awk '{print $1}' | sort -u); do
        # shellcheck disable=SC2086 # one argument per range
        address_in_ranges "$address" $OPENALGO_CLOUDFLARE_RANGES && return 0
    done
    return 1
}

# How <domain> reaches this server: "proxied" through Cloudflare, "direct",
# or "unknown" where DNS does not say: no answer, or this server's own hosts
# file has the name (cloud images put it there with the hostname).
OPENALGO_HOSTS_FILE=/etc/hosts
domain_route() {
    if domain_behind_cloudflare "$1"; then
        echo proxied
    elif awk -v name="$1" '{ sub(/#.*/, ""); for (i = 2; i <= NF; i++) if (tolower($i) == tolower(name)) found = 1 }
            END { exit !found }' "$OPENALGO_HOSTS_FILE" 2>/dev/null \
        || ! getent ahosts "$1" > /dev/null 2>&1; then
        echo unknown
    else
        echo direct
    fi
}

# The proxy addresses among <sources> (an nginx site's set_real_ip_from
# values), as networks, for the sign-in jail's ignoreip. Anything that is
# not an address or network (unix:, a name) is dropped. Fails when one
# trusts too much: a network wider than /8 (IPv4) or /16 (IPv6), /0
# included, lets nearly anyone name the visitor and pick whom to ban.
proxy_sources() {
    python3 -c 'import ipaddress, sys
out = set()
for s in sys.argv[1:]:
    if s.startswith("unix:"):
        continue
    try:
        n = ipaddress.ip_network(s, strict=False)
    except ValueError:
        continue
    if n.prefixlen < (8 if n.version == 4 else 16):
        sys.exit(1)
    out.add(str(n))
print(" ".join(sorted(out)))' "$@"
}

# Whether the networks before "--" cover every network after it.
networks_cover() {
    python3 -c 'import ipaddress, sys
i = sys.argv.index("--")
have = [ipaddress.ip_network(s) for s in sys.argv[1:i]]
need = [ipaddress.ip_network(s) for s in sys.argv[i + 1:]]
sys.exit(0 if all(any(n.version == h.version and n.subnet_of(h) for h in have) for n in need) else 1)' "$@" 2>/dev/null
}

# Whether the sign-in jail can watch <domain>'s OpenAlgo site <site file>,
# whose access log shows the address it would ban: the connecting address,
# or with real_ip set in that site the visitor's from its proxies. Prints
# those proxies for the jail's ignoreip; fails, saying why, when a ban
# could fall on a proxy and so on every visitor. Only the site's own file
# and its <cloudflare file> (cloudflare_file, if there is one) are read:
# settings elsewhere on the host do not decide what this log holds.
site_signin_sources() {
    local domain="$1" site="$2" files=("$2") raw=() sources
    [ -f "$site" ] || return 1
    [ ! -f "${3:-}" ] || files+=("$3")
    read -r -a raw <<< "$(awk '$1 == "set_real_ip_from" {sub(/;$/, "", $2); print $2}' "${files[@]}" | tr '\n' ' ')"
    if ! sources=$(proxy_sources ${raw[@]+"${raw[@]}"}); then
        log_message "fail2ban does not watch OpenAlgo's sign-in: ${site} trusts too wide a network as its proxy (set_real_ip_from), so a ban could fall on anyone." "$YELLOW"
        return 1
    fi
    if domain_behind_cloudflare "$domain"; then
        # shellcheck disable=SC2086 # one argument per network
        if ! grep -Eiq '^[[:space:]]*real_ip_header[[:space:]]+CF-Connecting-IP[[:space:]]*;' "${files[@]}" \
            || ! networks_cover $sources -- $OPENALGO_CLOUDFLARE_RANGES; then
            log_message "fail2ban does not watch OpenAlgo's sign-in: ${domain} goes through Cloudflare's proxy, and its site (${site}) does not read the visitor's address from Cloudflare (sudo openalgo-ctl cloudflare on), so nginx sees Cloudflare's addresses, which are never banned, and no visitor's. OpenAlgo's own sign-in limits still apply." "$YELLOW"
            return 1
        fi
    fi
    printf '%s' "$sources"
}

# The files in `nginx -T` output on standard input that set real_ip
# (set_real_ip_from or real_ip_header), one per line, comments ignored.
real_ip_files() {
    awk '
        /^# configuration file .*:$/ { file = substr($0, 22, length($0) - 22); next }
        {
            line = $0
            sub(/#.*/, "", line)
            if (line ~ /(^|[;{[:space:]])(set_real_ip_from|real_ip_header)[[:space:]]/) print file
        }
    ' | sort -u
}

# The first file in <real_ip files> (newline separated) that is none of
# the <own site files>, compared after links are followed, or nothing.
# A server block inherits real_ip from the http level, so a setting in
# any other file can change whose address a site logs.
real_ip_elsewhere() {
    local found="$1" file own resolved
    shift
    while IFS= read -r file; do
        [ -n "$file" ] || continue
        resolved=$(readlink -f "$file" 2>/dev/null || echo "$file")
        for own in "$@"; do
            [ "$resolved" = "$(readlink -f "$own" 2>/dev/null || echo "$own")" ] && continue 2
        done
        echo "$file"
        return 0
    done <<< "$found"
}

# Whether to watch OpenAlgo's sign-in, asked apart from SSH, default no,
# and only when every OpenAlgo site's log names visitors, never a proxy:
# real_ip set nowhere but in the OpenAlgo sites' own files (an http-level
# setting elsewhere reaches them unseen), and each site passing
# site_signin_sources. Prints the proxies the jail must never ban.
# Returns 1 for no.
SIGNIN_JAIL_QUESTION="Also ban addresses that keep failing OpenAlgo's sign-in? Answer no if a proxy or CDN sits in front of this server and nginx does not read the visitor's address from it (real_ip): it would ban the proxy, and with it every visitor."
signin_jail_wanted() {
    local instance domain sources all="" config elsewhere i sites=() domains=() proxied=()
    compgen -G '/var/log/nginx/*_access.log' >/dev/null || return 1
    for instance in $(native_instances) $(docker_instances); do
        domain=$(instance_domain "$instance")
        [ -n "$domain" ] || continue
        domains+=("$domain")
        sites+=("${NGINX_AVAILABLE}/openalgo-${instance}")
        proxied+=("$(cloudflare_file "$instance")")
    done
    if ! config=$(nginx -T 2>/dev/null); then
        log_message "fail2ban does not watch OpenAlgo's sign-in: nginx's settings could not be read (sudo nginx -T), so it is not known whose address its log holds." "$YELLOW"
        return 1
    fi
    elsewhere=$(real_ip_elsewhere "$(real_ip_files <<< "$config")" ${sites[@]+"${sites[@]}" "${proxied[@]}"})
    if [ -n "$elsewhere" ]; then
        log_message "fail2ban does not watch OpenAlgo's sign-in: ${elsewhere} sets real_ip for nginx, which can change whose address the OpenAlgo sites log, so a ban could fall on a proxy and block everyone. OpenAlgo's own sign-in limits still apply." "$YELLOW"
        return 1
    fi
    for i in ${domains[@]+"${!domains[@]}"}; do
        sources=$(site_signin_sources "${domains[$i]}" "${sites[$i]}" "${proxied[$i]}") || return 1
        all="${all} ${sources}"
    done
    answered_or_ask "$ANSWER_SIGNIN_JAIL" "$SIGNIN_JAIL_QUESTION" n || return 1
    # shellcheck disable=SC2086 # the networks, one per word
    printf '%s' "$(printf '%s\n' $all | sort -u | tr '\n' ' ')"
}

# The jails: SSH with the web's settings (5 failures in 10 minutes, a 1 hour
# ban), and with <signin> 1 OpenAlgo's sign-in (10 wrong passwords or codes
# in 10 minutes, a 1 hour ban from HTTP and HTTPS only, so SSH is never
# closed by it; the app's own limits slow a guesser long before that).
# <ignore> is never banned by either; <signin_ignore> adds what only the
# sign-in jail must never ban (the sites' proxies). A ban closes every port
# SSH listens on: fail2ban's own default is port 22 alone.
fail2ban_jails() {
    local ignore="$1" signin="$2" signin_ignore="${3:-}"
    printf '# Written by the OpenAlgo installer (server/install/lib/common.sh); running it\n# again rewrites this file.\n'
    printf '[sshd]\nenabled = true\nport = ssh%s\n' "$(ssh_ports | awk '$1 != 22 {printf ",%s", $1}')"
    printf 'maxretry = 5\nfindtime = 10m\nbantime = 1h\nignoreip = %s\n' "$ignore"
    # Without rsyslog (Debian 12 and 13) SSH logins are only in the journal.
    [ -f /var/log/auth.log ] || printf 'backend = systemd\n'
    [ "$signin" -eq 1 ] || return 0
    printf '\n[openalgo-signin]\nenabled = true\nfilter = openalgo-signin\nport = http,https\n'
    printf 'logpath = /var/log/nginx/*_access.log\nbackend = auto\nmaxretry = 10\nfindtime = 10m\nbantime = 1h\nignoreip = %s\n' "${ignore}${signin_ignore:+ ${signin_ignore}}"
}

# What the line above the sign-in jail's ignoreip starts with: it names the
# networks in ignoreip that are there as Cloudflare's, so that a later list
# takes the place of an earlier one.
JAIL_CLOUDFLARE="# Cloudflare's proxy, never banned here (update.sh keeps it current):"

# The jail file on standard input with Cloudflare's <networks> in the
# ignoreip of the sign-in jail, in place of the ones put there before. Its
# other addresses, the other jails and every other line stay as they are.
jail_sparing_cloudflare() {
    awk -v mark="$JAIL_CLOUDFLARE" -v networks="$*" '
        /^\[/ { signin = ($1 == "[openalgo-signin]") }
        signin && index($0, mark) == 1 {
            n = split(substr($0, length(mark) + 1), words, " ")
            for (i = 1; i <= n; i++) drop[words[i]] = 1
            next
        }
        signin && /^ignoreip[ \t]*=/ {
            sub(/^ignoreip[ \t]*=/, "")
            gsub(/,/, " ")
            n = split(networks, words, " ")
            for (i = 1; i <= n; i++) drop[words[i]] = 1
            line = "ignoreip ="
            n = split($0, words, " ")
            for (i = 1; i <= n; i++) if (!(words[i] in drop)) line = line " " words[i]
            print mark " " networks
            print line " " networks
            next
        }
        { print }'
}

# Lifts the sign-in jail's bans on addresses in Cloudflare's <networks>. A
# reload keeps every ban there is, also on an address that is ignored from
# then on, so the visitors behind it would stay locked out until it ends.
unban_cloudflare() {
    local networks="$1" address
    for address in $(fail2ban-client status openalgo-signin 2>/dev/null | sed -n 's/.*Banned IP list:[[:space:]]*//p'); do
        # shellcheck disable=SC2086 # one argument per network
        address_in_ranges "$address" $networks || continue
        if fail2ban-client set openalgo-signin unbanip "$address" >> "$LOG_FILE" 2>&1; then
            log_message "fail2ban had banned ${address}, which is Cloudflare's; visitors who come through it are let in again." "$GREEN"
        else
            log_message "fail2ban still bans ${address}, which is Cloudflare's, for up to an hour. To let it in now: sudo fail2ban-client set openalgo-signin unbanip ${address}" "$YELLOW"
        fi
    done
}

# Cloudflare's networks in the sign-in jail as they are now: <networks> (empty
# when its list could not be read), or read here without one. A domain can
# move behind Cloudflare's proxy at any time, and until `openalgo-ctl
# cloudflare on` nginx then logs Cloudflare's addresses: ten wrong passwords
# would ban one, and with it every visitor behind it. Nothing where that jail
# is off. A list that cannot be read changes nothing where one is in place; a
# jail without one gets OpenAlgo's own copy.
signin_jail_cloudflare() {
    local networks="${1:-}" jails
    grep -qs '^\[openalgo-signin\]' "$OPENALGO_JAIL_FILE" || return 0
    [ $# -gt 0 ] || networks=$(cloudflare_published)
    if [ -z "$networks" ]; then
        ! grep -qF "$JAIL_CLOUDFLARE" "$OPENALGO_JAIL_FILE" || return 0
        networks="$OPENALGO_CLOUDFLARE_RANGES"
    fi
    jails=$(jail_sparing_cloudflare "$networks" < "$OPENALGO_JAIL_FILE") || return 0
    printf '%s\n' "$jails" | put_host_file "$OPENALGO_JAIL_FILE" 0644 || return 0
    CHANGED=1
    # One that is off reads the file when it starts.
    systemctl is-active --quiet fail2ban || return 0
    if systemctl reload fail2ban || systemctl restart fail2ban; then
        log_message "fail2ban never bans Cloudflare's addresses at OpenAlgo's sign-in; its list of them is up to date." "$GREEN"
        unban_cloudflare "$networks"
    else
        log_message "fail2ban did not take Cloudflare's addresses (see: sudo journalctl -u fail2ban). The rest continues." "$YELLOW"
    fi
}

# fail2ban, asked (default no), as the web's installers: SSH, and beyond the
# web, asked again (default no, signin_jail_wanted), the sign-in of every
# OpenAlgo site on this server. The web leaves nginx jails off because its
# rate limit also covers webhooks, so a burst of alerts would ban their
# sender; this jail reads only the sign-in's wrong answers. The address
# running this installer and this server are never banned, nor is
# Cloudflare's proxy by the sign-in jail. Nothing here stops the
# installation.
FAIL2BAN_QUESTION="Set up fail2ban to block addresses that keep failing SSH logins?"
setup_fail2ban() {
    local ip ignore="127.0.0.1/8 ::1" changed=0 signin=0 tries=0 proxies="" networks=""
    answered_or_ask "$ANSWER_FAIL2BAN" "$FAIL2BAN_QUESTION" n || return 0
    log_message "\nfail2ban..." "$BLUE"
    if ! (apt_install fail2ban); then
        log_message "fail2ban could not be installed. The installation continues without it." "$YELLOW"
        return 0
    fi
    [ -f /var/log/auth.log ] || (apt_install python3-systemd) || true
    ip=$(ssh_client_address)
    [ -z "$ip" ] || ignore="${ignore} ${ip}"
    if proxies=$(signin_jail_wanted); then
        signin=1
        if signin_filter | put_host_file /etc/fail2ban/filter.d/openalgo-signin.conf 0644; then changed=1; fi
        networks=$(cloudflare_published)
        # Without an answer: the list the jail has from before, else OpenAlgo's copy.
        [ -n "$networks" ] || networks=$(sed -n "s|^${JAIL_CLOUDFLARE} ||p" "$OPENALGO_JAIL_FILE" 2>/dev/null) || true
    fi
    if fail2ban_jails "$ignore" "$signin" "${proxies% }" | jail_sparing_cloudflare "${networks:-$OPENALGO_CLOUDFLARE_RANGES}" \
        | put_host_file "$OPENALGO_JAIL_FILE" 0644; then changed=1; fi
    if [ "$changed" -eq 1 ] || ! systemctl is-active --quiet fail2ban; then
        CHANGED=1
        if ! { systemctl enable fail2ban >/dev/null 2>&1 && systemctl restart fail2ban; }; then
            log_message "fail2ban did not start (see: sudo journalctl -u fail2ban). The installation continues." "$YELLOW"
            return 0
        fi
    fi
    # fail2ban needs a moment after a restart before it answers.
    until fail2ban-client status >/dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -ge 10 ]; then
            log_message "fail2ban is installed but not answering (see: sudo fail2ban-client status). The installation continues." "$YELLOW"
            return 0
        fi
        sleep 1
    done
    log_message "fail2ban is on: an address is banned for 1 hour after 5 failed SSH logins in 10 minutes (jail sshd)." "$GREEN"
    if [ "$signin" -eq 1 ]; then
        log_message "  and after 10 wrong OpenAlgo passwords or codes in 10 minutes (jail openalgo-signin)." "$GREEN"
    fi
    if [ -n "$ip" ]; then
        log_message "The address you are installing from (${ip}) and this server itself are never banned." "$NC"
    else
        log_message "Your SSH address could not be found, so it is not exempt; only this server itself is. To exempt it, add it to the ignoreip lines in ${OPENALGO_JAIL_FILE} and run: sudo systemctl restart fail2ban" "$YELLOW"
    fi
    log_message "To unban an address: sudo fail2ban-client set sshd unbanip <ip> (or openalgo-signin)" "$NC"
    if [ "$signin" -eq 1 ]; then
        HOST_NOTES+=("fail2ban: SSH logins and OpenAlgo sign-ins (sudo fail2ban-client status).")
    else
        HOST_NOTES+=("fail2ban: SSH logins (sudo fail2ban-client status).")
    fi
}

# Asked only on a terminal without --yes, default no, and only when root may
# sign in to SSH with a password and already has a key: turns that password
# off for root alone. Nothing else about SSH is changed, here or anywhere
# in the installers: many traders sign in with a password from several
# computers.
OPENALGO_SSH_ROOT_FILE=/etc/ssh/sshd_config.d/10-openalgo-root-keys-only.conf

root_login_setting() {
    sshd_settings | awk '$1 == "permitrootlogin" {print $2}'
}

# Whether root's authorized keys file (sshd's AuthorizedKeysFile, %h and
# %u for root) holds a key.
root_has_ssh_key() {
    local files f
    files=$(sshd_settings | awk '$1 == "authorizedkeysfile" {$1 = ""; print}')
    for f in ${files:-.ssh/authorized_keys .ssh/authorized_keys2}; do
        f="${f//\%h//root}"
        f="${f//\%u/root}"
        case "$f" in /*) ;; *) f="/root/${f}" ;; esac
        [ -f "$f" ] && grep -Eq '(^|[[:space:]])(ssh-(ed25519|rsa|dss)|ecdsa-sha2-nistp(256|384|521)|sk-(ssh-ed25519|ecdsa-sha2-nistp256)@openssh\.com)[[:space:]]+AAAA' "$f" \
            && return 0
    done
    return 1
}

ROOT_KEYS_QUESTION="root can sign in to SSH with a password and also has an SSH key. Turn off root's password sign-in (its key keeps working; other users are not changed)?"

root_keys_only_offered() {
    [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ] && command -v sshd >/dev/null 2>&1 || return 1
    [ "$(root_login_setting)" = yes ] && root_has_ssh_key
}

offer_root_keys_only() {
    root_keys_only_offered || return 0
    answered_or_ask "$ANSWER_ROOT_KEYS" "$ROOT_KEYS_QUESTION" n || return 0
    printf '# Written by the OpenAlgo installer at your request: root signs in to SSH\n# with its key only. Delete this file and reload ssh to undo.\nPermitRootLogin prohibit-password\n' \
        | put_host_file "$OPENALGO_SSH_ROOT_FILE" 0644 || true
    case "$(sshd -t >> "$LOG_FILE" 2>&1 && root_login_setting)" in
        prohibit-password | without-password) ;;
        *)
            rm -f "$OPENALGO_SSH_ROOT_FILE"
            log_message "Root's SSH password sign-in was left as it was: another setting decides it (see: sudo sshd -T | grep -i permitrootlogin)." "$YELLOW"
            return 0
            ;;
    esac
    systemctl try-reload-or-restart ssh.service >> "$LOG_FILE" 2>&1 \
        || systemctl try-reload-or-restart sshd.service >> "$LOG_FILE" 2>&1 || true
    CHANGED=1
    log_message "root now signs in to SSH with its key only. Keep this session open and try a new SSH login before you close it. To undo: sudo rm ${OPENALGO_SSH_ROOT_FILE} && sudo systemctl reload ssh" "$GREEN"
    HOST_NOTES+=("SSH: root signs in with its key only (${OPENALGO_SSH_ROOT_FILE}).")
}

# ---------------------------------------------------------------- host hardening
# Safe defaults for any server on the internet, beyond the web's installers.
# Each is written to a file of its own, rewritten only when it differs, and
# none can cut off the operator: forwarding (Docker), IPv6 router
# advertisements and SSH are left alone.

# What the run did to the host as a whole, for print_host_summary.
HOST_NOTES=()

# Writes standard input to <path> (root's, <mode>) when it differs from the
# file there. Returns 1 when the file was already so.
put_host_file() {
    local dest="$1" mode="$2" tmp
    tmp=$(mktemp)
    cat > "$tmp"
    if [ -f "$dest" ] && cmp -s "$tmp" "$dest"; then
        rm -f "$tmp"
        return 1
    fi
    install -d -m 0755 "$(dirname "$dest")"
    install -m "$mode" -o root -g root "$tmp" "$dest"
    rm -f "$tmp"
    return 0
}

OPENALGO_UPDATES_FILE=/etc/apt/apt.conf.d/51openalgo-security-updates
OPENALGO_NEEDRESTART_FILE=/etc/needrestart/conf.d/90-openalgo.conf

# Security fixes only, every day, never a reboot. After the distribution's
# 50unattended-upgrades, whose origins it replaces (#clear); a file of your
# own named after this one still wins. Docker's repository is not among
# them, so Docker never updates (and restarts) by itself.
security_updates_settings() {
    cat <<'EOF'
// Written by the OpenAlgo installer (server/install/lib/common.sh); running it
// again rewrites this file. Security updates every day, from the security
// archive only, and never an automatic reboot.
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
#clear Unattended-Upgrade::Allowed-Origins;
#clear Unattended-Upgrade::Origins-Pattern;
Unattended-Upgrade::Origins-Pattern {
        "origin=Ubuntu,archive=${distro_codename}-security,label=Ubuntu";
        "origin=UbuntuESMApps,archive=${distro_codename}-apps-security";
        "origin=UbuntuESM,archive=${distro_codename}-infra-security";
        "origin=Debian,codename=${distro_codename}-security,label=Debian-Security";
        "origin=Debian,codename=${distro_codename},label=Debian-Security";
};
Unattended-Upgrade::Automatic-Reboot "false";
EOF
}

# A library update makes needrestart offer to restart what uses it, and on
# newer Ubuntu it restarts services by itself. OpenAlgo locks its keys at
# every start, so that would stop the API, webhooks and bots in the middle
# of a session until the trader signs in again; Docker's restart stops the
# containers. These are listed by needrestart, never restarted.
needrestart_settings() {
    cat <<'EOF'
# Written by the OpenAlgo installer (server/install/lib/common.sh); running it
# again rewrites this file. OpenAlgo locks its keys at every start, so it and
# Docker are restarted by you, outside market hours, never after an update.
$nrconf{override_rc}{qr(^openalgo@.+\.service$)} = 0;
$nrconf{override_rc}{qr(^docker\.service$)} = 0;
$nrconf{override_rc}{qr(^containerd\.service$)} = 0;
EOF
}

setup_security_updates() {
    local timer have
    log_message "\nAutomatic security updates (security fixes only, no automatic reboot)..." "$BLUE"
    have=$(dpkg-query -W -f='${Status}' unattended-upgrades 2>/dev/null) || have=""
    if ! grep -q 'ok installed' <<< "$have"; then
        apt_install unattended-upgrades
        CHANGED=1
    fi
    if security_updates_settings | put_host_file "$OPENALGO_UPDATES_FILE" 0644; then CHANGED=1; fi
    if needrestart_settings | put_host_file "$OPENALGO_NEEDRESTART_FILE" 0644; then CHANGED=1; fi
    for timer in apt-daily.timer apt-daily-upgrade.timer; do
        systemctl is-enabled --quiet "$timer" 2>/dev/null && systemctl is-active --quiet "$timer" && continue
        if systemctl enable --now "$timer" >> "$LOG_FILE" 2>&1; then
            CHANGED=1
        else
            log_message "${timer} could not be turned on (masked?), so updates do not run by themselves (see: systemctl status ${timer})." "$YELLOW"
        fi
    done
    have=$(apt-config dump 2>/dev/null) || have=""
    if grep -qx 'APT::Periodic::Unattended-Upgrade "1";' <<< "$have"; then
        HOST_NOTES+=("Security updates install by themselves every day (security fixes only; the server never reboots by itself, and OpenAlgo and Docker are never restarted by an update).")
    else
        log_message "Another file in /etc/apt/apt.conf.d turns automatic updates off, and it was left alone (see: apt-config dump | grep Periodic)." "$YELLOW"
    fi
}

OPENALGO_SYSCTL_FILE=/etc/sysctl.d/90-openalgo-hardening.conf

# Kernel network settings every internet-facing server should have. Not
# here: forwarding (Docker needs it), IPv6 router advertisements (many
# servers get their IPv6 address from them) and anything that changes
# which connections are accepted.
kernel_hardening_settings() {
    cat <<'EOF'
# Written by the OpenAlgo installer (server/install/lib/common.sh); running it
# again rewrites this file. A setting in /etc/sysctl.conf wins over this one.
# Forwarding is left alone: Docker needs it.

# Drop packets whose sender this server could not answer by any route (loose
# mode, so a server with several network links keeps working).
net.ipv4.conf.all.rp_filter = 2
net.ipv4.conf.default.rp_filter = 2
# No ICMP redirects taken or sent: nobody on the network can reroute traffic.
net.ipv4.conf.all.accept_redirects = 0
net.ipv4.conf.default.accept_redirects = 0
net.ipv4.conf.all.secure_redirects = 0
net.ipv4.conf.default.secure_redirects = 0
net.ipv6.conf.all.accept_redirects = 0
net.ipv6.conf.default.accept_redirects = 0
net.ipv4.conf.all.send_redirects = 0
net.ipv4.conf.default.send_redirects = 0
# No source-routed packets.
net.ipv4.conf.all.accept_source_route = 0
net.ipv4.conf.default.accept_source_route = 0
net.ipv6.conf.all.accept_source_route = 0
net.ipv6.conf.default.accept_source_route = 0
# SYN flood protection, and a log line for packets from impossible addresses.
net.ipv4.tcp_syncookies = 1
net.ipv4.conf.all.log_martians = 1
net.ipv4.conf.default.log_martians = 1
net.ipv4.icmp_echo_ignore_broadcasts = 1
net.ipv4.icmp_ignore_bogus_error_responses = 1
# Kernel addresses and the kernel log hidden from other users.
kernel.kptr_restrict = 2
kernel.dmesg_restrict = 1
# Links and files in shared folders such as /tmp cannot be used to trick a
# program running as another user.
fs.protected_hardlinks = 1
fs.protected_symlinks = 1
fs.protected_fifos = 1
fs.protected_regular = 2
EOF
}

setup_kernel_hardening() {
    log_message "\nKernel network settings (${OPENALGO_SYSCTL_FILE})..." "$BLUE"
    if kernel_hardening_settings | put_host_file "$OPENALGO_SYSCTL_FILE" 0644; then CHANGED=1; fi
    # A container-based server (LXC, OpenVZ) may refuse some: say so, carry on.
    if sysctl -q -e -p "$OPENALGO_SYSCTL_FILE" >> "$LOG_FILE" 2>&1; then
        HOST_NOTES+=("Kernel network settings hardened (${OPENALGO_SYSCTL_FILE}).")
    else
        log_message "This server did not take every kernel setting in ${OPENALGO_SYSCTL_FILE} (common on container-based servers); see ${LOG_FILE}. The installation continues." "$YELLOW"
    fi
}

OPENALGO_JOURNALD_FILE=/etc/systemd/journald.conf.d/90-openalgo.conf

# The app logs to the journal (natively) and Docker keeps 5 x 10 MB per
# container (docker-compose.yaml); nginx's own logrotate rotates
# /var/log/nginx/*.log, the OpenAlgo sites' logs included. What is left is
# a cap on the journal, unless you have set one.
setup_log_limits() {
    local own
    if ! command -v logrotate >/dev/null 2>&1; then
        apt_install logrotate
        CHANGED=1
    fi
    [ -f /etc/logrotate.d/nginx ] \
        || log_message "nginx has no logrotate file (/etc/logrotate.d/nginx), so its logs are not rotated." "$YELLOW"
    own=$(grep -ls '^[[:space:]]*SystemMaxUse=' /etc/systemd/journald.conf /etc/systemd/journald.conf.d/*.conf \
        | grep -vx "$OPENALGO_JOURNALD_FILE" || true)
    if [ -n "$own" ]; then
        log_message "The system journal's size: kept as set in ${own//$'\n'/, }." "$GREEN"
        return 0
    fi
    if printf '# Written by the OpenAlgo installer (server/install/lib/common.sh); running it\n# again rewrites this file, unless SystemMaxUse is set elsewhere.\n[Journal]\nSystemMaxUse=1G\n' \
        | put_host_file "$OPENALGO_JOURNALD_FILE" 0644; then
        systemctl restart systemd-journald >> "$LOG_FILE" 2>&1 || true
        CHANGED=1
    fi
    HOST_NOTES+=("The system journal, where OpenAlgo logs, keeps at most 1 GB.")
}

# The host steps every installer runs after the firewall.
harden_host() {
    setup_security_updates
    setup_kernel_hardening
    setup_log_limits
}

# Once per run, after the instances' summaries.
print_host_summary() {
    local note
    log_message "\nThis server:" "$GREEN"
    log_message "  Firewall: only SSH, HTTP and HTTPS come in." "$NC"
    for note in "${HOST_NOTES[@]}"; do
        log_message "  ${note}" "$NC"
    done
    [ -f "$OPENALGO_SSH_ROOT_FILE" ] || log_message "  SSH: settings not changed." "$NC"
    if [ -f /var/run/reboot-required ]; then
        log_message "  An update waits for a reboot. Reboot outside market hours, then sign in to OpenAlgo again." "$YELLOW"
    fi
}

# ---------------------------------------------------------------- backups

# Copies an instance's data folder, which must be stopped, to
# /var/backups/openalgo/<instance>/<timestamp>; prints the copy's path.
# With "kept" (openalgo-ctl backup) only the newest OPENALGO_BACKUPS_KEPT
# are kept (prune_backups); with "in-flight" (update.sh) nothing else is
# touched and the caller removes the copy once it is no longer needed
# (drop_backup), as the app's own upgrade backups live only for the start
# that made them (REL-02). A copy gets its name only once it is whole: one
# that failed is removed, and one that was interrupted (.partial) with the
# next backup or a reset.
backup_instance() {
    local instance="$1" kind="${2:-kept}" src dest partial="${OPENALGO_BACKUP_ROOT}/${1}/.partial"
    src=$(instance_data_path "$instance")
    [ -d "$src" ] || die "The data folder of ${instance} (${src}) is missing."
    dest="${OPENALGO_BACKUP_ROOT}/${instance}/$(date +%Y%m%d_%H%M%S)"
    [ "$kind" = kept ] || dest="${dest}_update"
    install -d -m 0700 "${OPENALGO_BACKUP_ROOT}" "${OPENALGO_BACKUP_ROOT}/${instance}"
    rm -rf -- "$partial"
    if ! cp -a "$src" "$partial"; then
        rm -rf -- "$partial"
        die "Could not back up ${instance}, so the incomplete copy was removed. Is the disk full? (df -h ${OPENALGO_BACKUP_ROOT})"
    fi
    mv "$partial" "$dest" || check_status "Could not back up ${instance}."
    [ "$kind" != kept ] || prune_backups "$instance" "$OPENALGO_BACKUPS_KEPT"
    echo "$dest"
}

# Removes update.sh's in-flight copy <path> of <instance> once the instance
# runs on the data it holds (the new version, or the old one put back).
drop_backup() {
    local instance="$1" path="$2"
    case "$path" in
        "${OPENALGO_BACKUP_ROOT}/${instance}/"*_update) ;;
        *) return 0 ;;
    esac
    [ -d "$path" ] || return 0
    rm -rf -- "$path"
    log_message "Removed the update's copy of ${instance} (${path}): it is running on that data now." "$NC"
}

# Removes an instance's backups but the newest <keep> (0: all of them).
# Backup names are timestamps, so their order is their age. Messages go to
# stderr: backup_instance's output is the new copy's path.
prune_backups() {
    local instance="$1" keep="$2" dir old
    dir="${OPENALGO_BACKUP_ROOT}/${instance}"
    [ -d "$dir" ] || return 0
    rm -rf -- "${dir:?}/.partial"
    while IFS= read -r old; do
        [ -n "$old" ] || continue
        rm -rf -- "${dir:?}/${old}"
        log_message "Removed the old backup ${dir}/${old}." "$NC"
    done < <(find "$dir" -mindepth 1 -maxdepth 1 -type d -name '[0-9]*_[0-9]*' -printf '%f\n' \
        | sort -r | tail -n +"$((keep + 1))")
}

# Puts a backup back in place of the instance's data folder (stopped).
restore_instance() {
    local instance="$1" backup="$2" dest
    dest=$(instance_data_path "$instance")
    # Never into / or nowhere: an empty path (a container gone after a
    # failed recreate) would copy the data over the root folder.
    [ -n "$dest" ] && [ "$dest" != / ] && [ -d "$dest" ] \
        || die "The data folder of ${instance} cannot be found, so ${backup} was not restored. Restore it by hand (server/README.md, Going back)."
    [ -n "$backup" ] && [ -d "$backup" ] || die "The backup ${backup} of ${instance} is missing."
    find "$dest" -mindepth 1 -delete
    cp -a "${backup}/." "$dest/" || check_status "Could not restore ${instance} from ${backup}."
}

# ---------------------------------------------------------------- native install steps

# Installs the package: the given .deb (--deb), else the release's
# (--version, or the latest) when none is installed yet. An installed
# package is left alone: update.sh moves it.
ensure_package() {
    local deb="$1" version="$2" have want
    have=$(installed_version)
    if [ -n "$deb" ]; then
        [ -f "$deb" ] || die "No package at ${deb}."
        want=$(dpkg-deb -f "$deb" Version)
        if [ "$have" = "$want" ]; then
            log_message "openalgo-server ${have}: already installed." "$GREEN"
            return 0
        fi
        [ -z "$have" ] || die "openalgo-server ${have} is installed. Move to ${want} with update.sh, which backs up and can roll back."
        verify_deb "$deb"
        install_deb "$deb"
        CHANGED=1
        return 0
    fi
    if [ -n "$have" ]; then
        if [ -n "$version" ] && [ "$version" != "$have" ]; then
            die "openalgo-server ${have} is installed. Move to ${version} with update.sh, which backs up and can roll back."
        fi
        log_message "openalgo-server ${have}: already installed." "$GREEN"
        return 0
    fi
    version="${version:-$(latest_version)}"
    [ -n "$version" ] && [ "$version" != null ] || die "Could not find the latest OpenAlgo release."
    log_message "\nInstalling openalgo-server ${version}..." "$BLUE"
    deb=$(download_deb "$version") || exit 1
    install_deb "$deb"
    CHANGED=1
}

# Refuses a domain another instance already serves.
check_domain_free() {
    local domain="$1" instance="$2" other
    for other in $(native_instances) $(docker_instances); do
        [ "$other" = "$instance" ] && continue
        if [ "$(instance_domain "$other")" = "$domain" ]; then
            die "${domain} is already served by instance ${other}."
        fi
    done
}

# Creates native instance <instance> for <domain> with the next free ports,
# sets its public address and creates a scripted account (--admin-user and
# the rest) or, with --setup-link, its setup link before its first start.
# An instance that exists is kept as it is (its domain must match).
create_native_instance() {
    local instance="$1" domain="$2" offset
    if [ -f "${OPENALGO_CONF_DIR}/${instance}.conf" ]; then
        keep_domain native "$instance" "$domain"
        ensure_proxy_secret "$instance" native
        scripted_account_before_start native "$instance"
        issue_setup_link_early native "$instance" "$domain"
        log_message "Instance ${instance} for ${domain}: already set up." "$GREEN"
        return 0
    fi
    check_domain_free "$domain" "$instance"
    offset=$(next_free_offset)
    install -d -m 0755 "$OPENALGO_CONF_DIR"
    ensure_proxy_secret "$instance" native
    install -d -o "$OPENALGO_USER" -g "$OPENALGO_USER" -m 0700 "${OPENALGO_DATA_ROOT}/${instance}"
    printf '# OpenAlgo server instance %s: its ports. No secrets belong here.\nHTTP_PORT=%s\nWS_PORT=%s\n' \
        "$instance" $((OPENALGO_FIRST_HTTP_PORT + offset)) $((OPENALGO_FIRST_WS_PORT + offset)) \
        > "${OPENALGO_CONF_DIR}/${instance}.conf"
    set_domain native "$instance" "$domain"
    scripted_account native "$instance"
    issue_setup_link_early native "$instance" "$domain"
    CHANGED=1
    log_message "Instance ${instance}: ports $((OPENALGO_FIRST_HTTP_PORT + offset)) and $((OPENALGO_FIRST_WS_PORT + offset)), data in ${OPENALGO_DATA_ROOT}/${instance}." "$GREEN"
}

# What the instance's nginx site needs (DOMAIN and INSTANCE set), without
# touching the site it has: the proxy secret, the certificate, and the
# values write_site fills in.
prepare_site() {
    local email="$1" no_tls="$2"
    ensure_proxy_secret "$INSTANCE" "$(instance_kind "$INSTANCE")"
    HTTP_PORT=$(instance_http_port "$INSTANCE")
    WS_PORT=$(instance_ws_port "$INSTANCE")
    obtain_certificate "$email" "$no_tls"
    nginx_http2_form
    tls_ocsp_lines "$TLS_CERT"
}

# The instance's nginx site with its certificate (DOMAIN and INSTANCE set),
# sending the instance's proxy secret.
setup_site() {
    prepare_site "$1" "$2"
    if write_site openalgo.conf.template; then
        CHANGED=1
    fi
}

# Starts the instance if it is not running, then waits for it to answer.
start_and_wait() {
    local instance="$1" port
    port=$(instance_http_port "$instance")
    if ! instance_running "$instance"; then
        kept_offline "$instance" && exit 1
        log_message "\nStarting ${instance}..." "$BLUE"
        if [ "$(instance_kind "$instance")" = native ]; then
            systemctl enable --now "openalgo@${instance}" >> "$LOG_FILE" 2>&1 \
                || check_status "openalgo@${instance} did not start (see: sudo journalctl -u openalgo@${instance})."
        else
            compose "$instance" up -d >> "$LOG_FILE" 2>&1 || check_status "${instance} did not start (see: sudo openalgo-ctl logs ${instance})."
        fi
        CHANGED=1
    fi
    wait_for_app "$port" || die "${instance} is not answering on port ${port} (see: sudo openalgo-ctl logs ${instance})."
}

print_summary() {
    local instance="$1" domain="$2"
    log_message "\nOpenAlgo for ${domain} is running." "$GREEN"
    log_message "  Open:                  https://${domain}" "$NC"
    log_message "  Broker redirect URL:   https://${domain}/<broker>/callback (for example https://${domain}/zerodha/callback)" "$NC"
    log_message "  SDK and API base URL:  https://${domain}   feed: wss://${domain}/ws" "$NC"
    log_message "  Manage it:             sudo openalgo-ctl status|logs|restart|backup|setup-link|two-factor|reset ${instance}" "$NC"
    log_message "After every restart of the server, sign in again: until then the API, webhooks and bots wait." "$YELLOW"
    cloudflare_note "$instance" "$domain"
}

# A run that changed nothing says so (a second install.sh run).
report_changes() {
    if [ "$CHANGED" -eq 0 ]; then
        log_message "Nothing changed: this server was already set up this way." "$GREEN"
    fi
}
