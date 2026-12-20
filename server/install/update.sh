#!/usr/bin/env bash
# OpenAlgo server: update every instance on this host, native and Docker
# (docs/server-build.md, W9).
#
#   sudo ./update.sh                    the latest release
#   sudo ./update.sh --version 1.0.15   a given release, newer than the installed one
#
# It only moves forward. A version older than the installed one is refused
# before anything stops: an older version refuses data a newer one has
# opened. Going back is the manual restore in the install guide
# (server/README.md, "Going back to an earlier version").
#
# 1. Finds every instance (systemd units and Docker compose projects).
# 2. Runs only between 00:30 and 08:00 IST unless --force: an update
#    restarts OpenAlgo, which then waits for you to sign in, and that window
#    is after MCX's evening session (to 23:55) and before the morning's
#    pre-open.
# 3. Stops each instance and copies its data folder to
#    /var/backups/openalgo/<instance>/<timestamp>.
# 4. Installs the new package (checksum verified) or pulls the new image by
#    digest, refused unless the pinned cosign verifies its signature.
# 5. Starts each instance (the data is upgraded as it opens) and waits for
#    it to answer.
# 6. Rolls back what does not come up: the previous package or image, the
#    backed-up data, started again, and says so.
#
# Options: --version <x.y.z>, --force; --deb <file> (a package file) and
# --image <ref> (an image already on this host); --skip-verify (do not
# check the image's signature: warns, and the log records it). It asks no
# questions, so it runs the same from a terminal or a scheduled job.

set -euo pipefail

# lib/common.sh beside this script, installed by the package, or downloaded.
common_sh() {
    local here f
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    for f in "${here}/lib/common.sh" /usr/share/openalgo-server/lib/common.sh \
        /usr/local/share/openalgo-server/lib/common.sh; do
        # Not from a folder others can write to (the script run from /tmp):
        # a planted lib/common.sh would run as root.
        [ -f "$f" ] && [ -z "$(find "$(dirname "$f")" "$(dirname "$(dirname "$f")")" -maxdepth 0 -perm -o+w 2>/dev/null)" ] \
            && { echo "$f"; return 0; }
    done
    f=$(mktemp)
    curl -fsSL -m 60 --retry 3 -o "$f" \
        https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/lib/common.sh \
        || { echo "Could not download the installer's shared file (lib/common.sh)." >&2; exit 1; }
    echo "$f"
}
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$(common_sh)"

VERSION="" DEB="" IMAGE="" FORCE=0
while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION="${2:?--version needs a value}"; VERSION="${VERSION#v}"; shift 2 ;;
        --deb) DEB="$(readlink -f "${2:?--deb needs a file}")"; shift 2 ;;
        --image) IMAGE="${2:?--image needs a value}"; shift 2 ;;
        --skip-verify) SKIP_VERIFY=1; shift ;;
        --force) FORCE=1; shift ;;
        -h | --help) sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown option $1 (see --help)." >&2; exit 2 ;;
    esac
done

# The update window, 00:30 to 08:00 IST: after MCX's evening session, which
# runs to 23:55, and before the 09:00 pre-open, with time to sign in again.
# Crypto trades around the clock, so a crypto run is interrupted whenever it
# runs.
refuse_market_hours() {
    local now
    now=$(TZ=Asia/Kolkata date +%H%M)
    if [ "$FORCE" -eq 0 ] && { [ "$((10#$now))" -lt 30 ] || [ "$((10#$now))" -ge 800 ]; }; then
        die "It is $(TZ=Asia/Kolkata date +%H:%M) IST. An update restarts OpenAlgo, which then waits for you to sign in, so it runs only between 00:30 and 08:00 IST, after MCX closes and before the market opens. To update now anyway: --force."
    fi
}

# update.sh only moves forward: the data folder records the version that
# last opened it, and an older version refuses it. Compares release
# versions only (x.y.z); an image given by --image is not compared.
refuse_older() {
    local have="$1" want="$2" what="$3" release='^[0-9]+\.[0-9]+\.[0-9]+$'
    [[ "$have" =~ $release ]] && [[ "$want" =~ $release ]] || return 0
    if dpkg --compare-versions "$want" lt "$have"; then
        log_message "${what} runs ${have}, and ${want} is older, so nothing was changed. update.sh only moves forward: an older version refuses data a newer one has opened. To go back, see \"Going back to an earlier version\" in the install guide." "$RED"
        return 1
    fi
}

# The release version in an image reference (<image>:<x.y.z>@sha256:...).
image_version() {
    local ref="${1%@*}"
    [ "$ref" != "${ref##*:}" ] && echo "${ref##*:}"
}

# Instances this run stopped. A step that dies (die exits the script, even
# inside `|| rc=1`: the package manager's lock held past its timeout, a full
# disk) must not leave traders offline, so on any exit each one that is not
# running is started again (security review 2026-12-20).
STOPPED=()
# shellcheck disable=SC2329 # run by the EXIT trap below
start_stopped() {
    local i
    for i in "${STOPPED[@]+"${STOPPED[@]}"}"; do
        instance_running "$i" && continue
        log_message "Starting ${i} again (sign in afterwards)." "$YELLOW"
        start_instance "$i" || log_message "${i} did not start (see: sudo openalgo-ctl logs ${i})." "$RED"
    done
}
trap start_stopped EXIT

# Native instances share one package: all are stopped and backed up, the
# package moves, and if any instance does not come up, the old package and
# every instance's backup go back (they were all upgraded by the new one).
# Called as `update_native ... || rc=1`, where set -e does not apply, so
# every step that fails returns by itself.
update_native() {
    local instances=("$@") old new_deb new old_deb i failed=()
    declare -A backups=()
    detect_arch
    old=$(installed_version) || old=""
    [ -n "$old" ] || die "Native instances exist but the openalgo-server package is not installed."
    if [ -n "$DEB" ]; then
        new_deb="$DEB"
    else
        new_deb=$(download_deb "${VERSION:-$(latest_version)}") || return 1
    fi
    new=$(dpkg-deb -f "$new_deb" Version) || { log_message "${new_deb} is not a package." "$RED"; return 1; }
    refuse_older "$old" "$new" "This server" || return 1
    if [ "$new" = "$old" ] && [ -z "$DEB" ]; then
        log_message "openalgo-server ${old}: already this version." "$GREEN"
        return 0
    fi
    old_deb="${OPENALGO_PACKAGE_CACHE}/openalgo-server_${old}_${ARCH}.deb"
    [ -f "$old_deb" ] || old_deb=$(download_deb "$old") \
        || { log_message "The installed version ${old} cannot be fetched again to roll back to, so nothing was updated." "$RED"; return 1; }
    log_message "\nUpdating openalgo-server ${old} to ${new} (${instances[*]})..." "$BLUE"
    for i in "${instances[@]}"; do
        STOPPED+=("$i")
        stop_instance "$i"
        if ! backups[$i]=$(backup_instance "$i"); then
            log_message "The backup of ${i} failed, so nothing was updated." "$RED"
            local j
            for j in "${instances[@]}"; do start_instance "$j" || true; done
            return 1
        fi
        log_message "Backup of ${i}: ${backups[$i]}" "$GREEN"
    done
    install_deb "$new_deb"
    for i in "${instances[@]}"; do
        start_instance "$i" || true
        wait_for_app "$(instance_http_port "$i")" 300 || failed+=("$i")
    done
    if [ ${#failed[@]} -eq 0 ]; then
        log_message "openalgo-server ${new}: every native instance is up." "$GREEN"
        return 0
    fi
    log_message "Not answering on ${new}: ${failed[*]}. Rolling back to ${old}..." "$RED"
    for i in "${instances[@]}"; do stop_instance "$i" || true; done
    install_deb "$old_deb"
    for i in "${instances[@]}"; do
        restore_instance "$i" "${backups[$i]}"
        start_instance "$i" || true
        wait_for_app "$(instance_http_port "$i")" 300 \
            || log_message "${i} does not answer on ${old} either (see: sudo openalgo-ctl logs ${i})." "$RED"
    done
    log_message "Rolled back to openalgo-server ${old}, with the data as it was before the update." "$YELLOW"
    return 1
}

# A Docker instance moves on its own: image, backup and rollback are its own.
# Called as `update_docker ... || rc=1` (no set -e): an image that is not
# pulled or not verified returns before the instance is touched.
update_docker() {
    local i="$1" old new backup
    old=$(docker_image_of "$i")
    if [ -n "$IMAGE" ]; then
        new=$(local_image "$IMAGE") || return 1
    else
        local want="${VERSION:-$(latest_version)}"
        refuse_older "$(image_version "$old" || true)" "$want" "$i" || return 1
        new=$(pull_image "$want") || return 1
    fi
    [ -n "$new" ] || return 1
    if [ "$new" = "$old" ] && [ -z "$IMAGE" ]; then
        log_message "${i}: already ${old}." "$GREEN"
        return 0
    fi
    log_message "\nUpdating ${i}: ${old} to ${new}..." "$BLUE"
    STOPPED+=("$i")
    stop_instance "$i"
    if ! backup=$(backup_instance "$i"); then
        log_message "The backup of ${i} failed, so it was not updated." "$RED"
        start_instance "$i" || true
        return 1
    fi
    log_message "Backup of ${i}: ${backup}" "$GREEN"
    set_docker_image "$i" "$new"
    start_instance "$i" || true
    if wait_for_app "$(instance_http_port "$i")" 300; then
        log_message "${i}: up on ${new}." "$GREEN"
        return 0
    fi
    log_message "${i} is not answering on ${new}. Rolling back to ${old}..." "$RED"
    stop_instance "$i" || true
    set_docker_image "$i" "$old"
    restore_instance "$i" "$backup"
    start_instance "$i" || true
    wait_for_app "$(instance_http_port "$i")" 300 \
        || log_message "${i} does not answer on ${old} either (see: sudo openalgo-ctl logs ${i})." "$RED"
    log_message "${i}: rolled back to ${old}, with the data as it was before the update." "$YELLOW"
    return 1
}

require_root
init_log update
note_skip_verify
refuse_market_hours
mapfile -t NATIVE < <(native_instances)
mapfile -t DOCKER < <(docker_instances)
[ ${#NATIVE[@]} -gt 0 ] || [ ${#DOCKER[@]} -gt 0 ] || die "There is no OpenAlgo instance on this server to update."
rc=0
if [ ${#NATIVE[@]} -gt 0 ]; then
    update_native "${NATIVE[@]}" || rc=1
fi
if [ ${#DOCKER[@]} -gt 0 ]; then
    detect_arch
    install_cosign
fi
for i in "${DOCKER[@]}"; do
    update_docker "$i" || rc=1
done
log_message "\nSign in again on each instance: until then the API, webhooks and bots wait." "$YELLOW"
exit "$rc"
