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
# 3. Gives every instance its proxy secret and a site that sends it (an
#    install from before the secret), before anything stops.
# 4. Stops each instance and copies its data folder to
#    /var/backups/openalgo/<instance>/<timestamp>_update.
# 5. Installs the new package (refused unless the pinned cosign verifies
#    the release workflow's signature) or pulls the new image by digest,
#    refused unless the pinned cosign verifies its signature.
# 6. Starts each instance (the data is upgraded as it opens) and waits for
#    it to answer, then removes the copy: a backup lives only for the
#    update that made it, as the app's own (REL-02).
# 7. Rolls back what does not come up: the previous package or image, the
#    backed-up data, started again, and says so.
# 8. Once an instance runs the new version, brings the server's own files to
#    it: the settings nginx's OpenAlgo sites share and, on a Docker host,
#    openalgo-ctl and the files it uses, from the release's signed package.
#    They work with the version before it too. On a Docker host, old images
#    that no instance uses, or would go back to, are removed.
#
# Options: --version <x.y.z>, --force; --deb <file> (a package file, with
# its signature <file>.sigstore.json from the release beside it) and
# --image <ref> (an image already on this host); --skip-verify (do not
# check the signatures of the package and the image: warns, and the log
# records it). It asks no questions, so it runs the same from a terminal or
# a scheduled job.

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
common=$(common_sh update.sh "$@")
case "$common" in */common.sh) ;; *) exec bash "$common" "$@" ;; esac
# shellcheck source-path=SCRIPTDIR source=lib/common.sh
. "$common"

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

# update.sh only moves forward: the data folder records the version that
# last opened it, and an older version refuses it. Compares release
# versions only (x.y.z): an image given by --image by its version label,
# which every published image carries; an image without one (built
# yourself) cannot be compared.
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

# The version an image on this server says it is (its version label), else
# the release tag it was named by.
running_image_version() {
    local label
    label=$(docker image inspect -f "{{ index .Config.Labels \"${OPENALGO_VERSION_LABEL}\" }}" "$1" 2>/dev/null || true)
    if [ -n "$label" ] && [ "$label" != "<no value>" ]; then
        echo "$label"
    else
        image_version "$1"
    fi
}

trap start_stopped EXIT

# 1 once a Docker instance runs the version asked for.
DOCKER_CURRENT=0

# Native instances share one package: all are stopped and backed up, the
# package moves, and if any instance does not come up, the old package and
# every instance's backup go back (they were all upgraded by the new one).
# Called as `update_native ... || rc=1`, where set -e does not apply, so
# every step that fails returns by itself.
update_native() {
    local instances=() old new_deb new old_deb i failed=()
    declare -A backups=()
    # Only the instances running now are stopped, backed up and started
    # again: one that was stopped (taken offline by the installer, or by
    # hand) stays stopped, and its data is upgraded when it next starts.
    for i in "$@"; do
        if instance_running "$i"; then
            instances+=("$i")
        else
            log_message "${i} is stopped, so it stays stopped." "$YELLOW"
        fi
    done
    detect_arch
    old=$(installed_version) || old=""
    [ -n "$old" ] || die "Native instances exist but the openalgo-server package is not installed."
    if [ -n "$DEB" ]; then
        new_deb="$DEB"
        verify_deb "$new_deb"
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
        stop_for_now "$i"
        if ! backups[$i]=$(backup_instance "$i" in-flight); then
            log_message "The backup of ${i} failed, so nothing was updated." "$RED"
            local j
            for j in "${instances[@]}"; do
                start_instance "$j" || true
                drop_backup "$j" "${backups[$j]:-}"
            done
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
        for i in "${instances[@]}"; do drop_backup "$i" "${backups[$i]}"; done
        # From the package that was just installed.
        (refresh_nginx) || return 1
        return 0
    fi
    log_message "Not answering on ${new}: ${failed[*]}. Rolling back to ${old}..." "$RED"
    for i in "${instances[@]}"; do stop_instance "$i" || true; done
    install_deb "$old_deb"
    for i in "${instances[@]}"; do
        restore_instance "$i" "${backups[$i]}"
        start_instance "$i" || true
        if wait_for_app "$(instance_http_port "$i")" 300; then
            drop_backup "$i" "${backups[$i]}"
        else
            log_message "${i} does not answer on ${old} either (see: sudo openalgo-ctl logs ${i}). Its data before the update is kept in ${backups[$i]}." "$RED"
        fi
    done
    log_message "Rolled back to openalgo-server ${old}, with the data as it was before the update." "$YELLOW"
    return 1
}

# A Docker instance moves on its own: image, backup and rollback are its own.
# Called as `update_docker ... || rc=1` (no set -e): an image that is not
# pulled or not verified returns before the instance is touched. Its
# compose file gets the proxy secret if it lacks it, and goes back as it
# was with a rollback.
update_docker() {
    local i="$1" old new backup file
    # A stopped instance (taken offline by the installer, or by hand) is
    # not updated, so the update never starts it.
    if ! instance_running "$i"; then
        log_message "${i} is stopped, so it was not updated; start it and run this again to update it." "$YELLOW"
        return 0
    fi
    file="${OPENALGO_DOCKER_ROOT}/${i}/docker-compose.yaml"
    old=$(docker_image_of "$i")
    if [ -n "$IMAGE" ]; then
        new=$(local_image "$IMAGE") || return 1
        refuse_older "$(running_image_version "$old" || true)" \
            "$(running_image_version "$new" || true)" "$i" || return 1
    else
        local want="${VERSION:-$(latest_version)}"
        refuse_older "$(image_version "$old" || true)" "$want" "$i" || return 1
        new=$(pull_image "$want") || return 1
    fi
    [ -n "$new" ] || return 1
    if [ "$new" = "$old" ] && [ -z "$IMAGE" ]; then
        log_message "${i}: already ${old}." "$GREEN"
        DOCKER_CURRENT=1
        return 0
    fi
    log_message "\nUpdating ${i}: ${old} to ${new}..." "$BLUE"
    stop_for_now "$i"
    if ! backup=$(backup_instance "$i" in-flight); then
        log_message "The backup of ${i} failed, so it was not updated." "$RED"
        start_instance "$i" || true
        return 1
    fi
    log_message "Backup of ${i}: ${backup}" "$GREEN"
    cp -p "$file" "${file}.before-update"
    if ! upgrade_compose "$i"; then
        rm -f "${file}.before-update"
        start_instance "$i" || true
        drop_backup "$i" "$backup"
        return 1
    fi
    set_docker_image "$i" "$new"
    start_instance "$i" || true
    if wait_for_app "$(instance_http_port "$i")" 300; then
        log_message "${i}: up on ${new}." "$GREEN"
        DOCKER_CURRENT=1
        rm -f "${file}.before-update"
        # What going back needs, kept by remove_old_images. Unwritten, it
        # keeps the newest of the old ones instead.
        [ "$new" = "$old" ] || printf '%s\n' "$old" > "$(previous_image_file "$i")" || rm -f "$(previous_image_file "$i")"
        drop_backup "$i" "$backup"
        return 0
    fi
    log_message "${i} is not answering on ${new}. Rolling back to ${old}..." "$RED"
    stop_instance "$i" || true
    mv "${file}.before-update" "$file"
    restore_instance "$i" "$backup"
    start_instance "$i" || true
    if wait_for_app "$(instance_http_port "$i")" 300; then
        drop_backup "$i" "$backup"
    else
        log_message "${i} does not answer on ${old} either (see: sudo openalgo-ctl logs ${i}). Its data before the update is kept in ${backup}." "$RED"
    fi
    log_message "${i}: rolled back to ${old}, with the data as it was before the update." "$YELLOW"
    return 1
}

# Every instance's proxy secret and a site that sends it, for an install
# made before the secret existed (docs/server-build.md, W5). Before
# anything stops: the new version's unit and compose file need the secret,
# and a site that already sends it is left alone. nginx is checked and
# reloaded by each site's change (upgrade_site), else here.
prepare_instances() {
    local i
    for i in "$@"; do
        ensure_proxy_secret "$i" "$(instance_kind "$i")"
    done
    install_nginx_shared
    for i in "$@"; do
        upgrade_site "$i" || true
        # Cloudflare's addresses as they are now, where they are in use. What
        # goes wrong leaves the ones in place, and stops no update.
        [ ! -f "$(cloudflare_file "$i")" ] || (cloudflare_on "$i") || true
    done
    # And in the sign-in jail, whether or not a site is behind Cloudflare.
    (signin_jail_cloudflare) || true
    nginx -t >> "$LOG_FILE" 2>&1 || die "nginx refused its configuration (nginx -t), so nothing was updated. See ${LOG_FILE}."
    systemctl reload nginx || check_status "nginx did not reload."
}

# What every OpenAlgo site shares, from this version's files, once the
# instances run it.
refresh_nginx() {
    install_nginx_shared
    if [ -f "${NGINX_AVAILABLE}/openalgo-default" ]; then
        install_nginx_file "$(shared_file nginx/openalgo-default.conf)" "${NGINX_AVAILABLE}/openalgo-default" || true
    fi
    systemctl reload nginx || check_status "nginx did not reload."
}

# The files of the release a Docker host is updated to, fetched and checked
# before anything stops: without them nothing is updated. An image of your
# own (--image) may be of no release; then the files stay as they are.
TOOLS_READY=0
fetch_tools() {
    local label
    [ ! -x "$OPENALGO_PACKAGE_CTL" ] || return 0
    if [ -n "$IMAGE" ] && [ -z "$VERSION" ]; then
        label=$(running_image_version "$IMAGE") || label=""
        if [[ "$label" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] && (VERSION="$label" fresh_tools > /dev/null); then
            VERSION="$label"
        else
            log_message "openalgo-ctl and the nginx files stay as they are: the files of ${IMAGE}'s release (${label:-none}) could not be had. Name the release to take them from with --version." "$YELLOW"
            return 0
        fi
    else
        fresh_tools > /dev/null || die "The files of OpenAlgo ${VERSION} for this server could not be had, so nothing was updated."
    fi
    TOOLS_READY=1
}

# openalgo-ctl, the shared file and the nginx files of the version the
# instances now run.
refresh_tools() {
    install_tools
    refresh_nginx
    prune_release_files "$VERSION"
    log_message "openalgo-ctl and the nginx files of this server: $(cat "${OPENALGO_TOOLS}/version" 2>/dev/null || echo "$VERSION")." "$GREEN"
}

require_root
init_log update
note_skip_verify
refuse_market_hours "$FORCE" "An update"
mapfile -t NATIVE < <(native_instances)
mapfile -t DOCKER < <(docker_instances)
[ ${#NATIVE[@]} -gt 0 ] || [ ${#DOCKER[@]} -gt 0 ] || die "There is no OpenAlgo instance on this server to update."
# One version for the whole run, whatever is published meanwhile.
if [ -z "$VERSION" ] && { [ -z "$DEB" ] || [ ${#NATIVE[@]} -eq 0 ]; } && { [ -z "$IMAGE" ] || [ ${#DOCKER[@]} -eq 0 ]; }; then
    VERSION=$(latest_version) || die "Could not ask GitHub for the latest release, so nothing was updated. Check this server's internet access, or name the release with --version."
fi
if [ ${#DOCKER[@]} -gt 0 ]; then
    detect_arch
    install_cosign
    fetch_tools
fi
prepare_instances "${NATIVE[@]}" "${DOCKER[@]}"
rc=0
if [ ${#NATIVE[@]} -gt 0 ]; then
    update_native "${NATIVE[@]}" || rc=1
fi
for i in "${DOCKER[@]}"; do
    update_docker "$i" || rc=1
done
if [ "$TOOLS_READY" -eq 1 ] && [ "$DOCKER_CURRENT" -eq 1 ] && ! (refresh_tools); then
    log_message "The instances above run as they say, but this server's own files (openalgo-ctl, the nginx settings) were not all brought to ${VERSION}. Fix the cause above and run update.sh again." "$RED"
    rc=1
fi
if [ ${#DOCKER[@]} -gt 0 ] && [ "$rc" -eq 0 ]; then
    # With the package on this host too, openalgo-ctl is the package's.
    [ ! -x "$OPENALGO_PACKAGE_CTL" ] || install_tools
    remove_old_images || true
fi
for i in "${NATIVE[@]}" "${DOCKER[@]}"; do
    [ ! -f "$(cloudflare_file "$i")" ] || cloudflare_note "$i" "$(instance_domain "$i")"
done
log_message "\nSign in again on each instance: until then the API, webhooks and bots wait." "$YELLOW"
exit "$rc"
