#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): update.sh on a stubbed host
# (stub-host.sh, with the library's own nginx functions and a stand-in for
# Docker's images and containers): what a Docker host keeps of a release
# (openalgo-ctl, the shared file, the nginx files) follows its instances to
# the new version and only then, and old images go while nothing uses them
# or would go back to them.
#
#   server/ci/test-update.sh

# The stubs are called by the script under test, which also expands CASE.
# shellcheck disable=SC2329,SC2016
set -euo pipefail
# shellcheck source-path=SCRIPTDIR source=stub-host.sh
. "$(dirname "${BASH_SOURCE[0]}")/stub-host.sh"
export REAL_SITES=1
repo_image=ghcr.io/marketcalls/openalgo-server

# Docker's images as ${T}/docker/images/<id> (its version label, then its
# tags) and containers as ${T}/docker/containers/<instance> (their image).
cat > "${tmp}/docker-stubs" <<'STUBS'
R=ghcr.io/marketcalls/openalgo-server
docker() {
    local id ref
    case "$1 ${2:-}" in
        "ps -aq") ls "${T}/docker/containers" ;;
        "inspect -f") case "$3" in *Health*) echo healthy ;; '{{.Image}}') cat "${T}/docker/containers/$4" ;; esac ;;
        "image ls") for id in $(ls "${T}/docker/images"); do echo "$id"; echo "$id"; done ;;
        "image rm")
            ! grep -rqx "$3" "${T}/docker/containers" || { echo "image is being used" >&2; return 1; }
            call "remove $3"
            rm "${T}/docker/images/$3"
            ;;
        "image inspect")
            ref="$5"
            id="${ref##*@}"
            [ -f "${T}/docker/images/${id}" ] || id=$(grep -lx "$ref" "${T}"/docker/images/* 2>/dev/null | sed 's#.*/##')
            [ -n "$id" ] || return 1
            case "$4" in
                *.Id*) echo "$id" ;;
                *RepoDigests*) case "$id" in own*) ;; *) echo "${R}@${id}" ;; esac ;;
                *RepoTags*) sed 1d "${T}/docker/images/${id}"; echo ;;
                *Labels*) sed -n 1p "${T}/docker/images/${id}" ;;
            esac
            ;;
    esac
}
pull_image() {
    printf '%s\n' "$1" "${R}:$1" > "${T}/docker/images/sha256:$1"
    echo "${R}:$1@sha256:$1"
}
latest_version() { echo 1.0.15; }
docker_data_path() { echo "${T}/data/$1"; }
eval "stubbed_$(declare -f compose)"
compose() {
    case "$2" in
        config) docker_image_of "$1" ;;
        up) sed 's/.*@//' <<< "$(docker_image_of "$1")" > "${T}/docker/containers/$1"; stubbed_compose "$@" ;;
        *) stubbed_compose "$@" ;;
    esac
}
# The new version does not answer: BROKEN=<version>.
wait_for_app() { [ -z "${BROKEN:-}" ] || ! grep -rq "sha256:${BROKEN}$" "${T}/docker/containers"; }
dpkg() { [ "$(printf '%s\n' "$2" "$4" | sort -V | sed -n 1p)" = "$2" ] && [ "$2" != "$4" ]; }
eval "${THEN:-}"
STUBS
export CASE='. "${T}/docker-stubs"'

image() { printf '%s\n' "$1" "${@:2}" > "${tmp}/docker/images/${id:-sha256:$1}"; }
# A Docker instance <name> on <version>, running, on port <port>.
instance() {
    local name="$1" version="$2" port="$3"
    mkdir -p "${tmp}/opt/${name}" "${tmp}/data/${name}"
    # The reference compose file as the installer fills it in.
    sed -e "s|^    image: .*|    image: ${repo_image}:${version}@sha256:${version}|" \
        -e "s|\"127.0.0.1:\${HTTP_PORT:-5000}:5000\"|\"127.0.0.1:${port}:5000\"|" \
        "${install_dir}/../../docker-compose.yaml" > "${tmp}/opt/${name}/docker-compose.yaml"
    echo "${name}.example.com" > "${tmp}/opt/${name}/domain"
    : > "${tmp}/running/${name}"
    echo "sha256:${version}" > "${tmp}/docker/containers/${name}"
    image "$version" "${repo_image}:${version}"
}
# A Docker host 1.0.14 installed: its tools and nginx files, one instance.
docker_host() {
    downloaded
    fresh
    mkdir -p "${tmp}"/docker/{images,containers} "${tmp}"/tools/{lib,nginx} "${tmp}"/nginx/{conf.d,snippets} "${tmp}/cache/files-1.0.14"
    : > "${tmp}/cache/openalgo-server_1.0.14_amd64.deb"
    echo "# 1.0.14's" | tee "${tmp}/tools/lib/common.sh" "${tmp}/openalgo-ctl" "${tmp}/tools/docker-compose.yaml" \
        "${tmp}/nginx/conf.d/openalgo.conf" "${tmp}/nginx/snippets/openalgo-proxy.conf" > /dev/null
    for f in "${install_dir}"/../nginx/*; do echo "# 1.0.14's" > "${tmp}/tools/nginx/${f##*/}"; done
    instance one 1.0.14 5000
}
package="${tmp}/release/usr/share/openalgo-server"
# What is not the new release's, or nothing.
not_new() {
    local f
    cmp -s "${package}/lib/common.sh" "${tmp}/tools/lib/common.sh" || echo "common.sh is not the release's"
    cmp -s "${tmp}/release/usr/bin/openalgo-ctl" "${tmp}/openalgo-ctl" || echo "openalgo-ctl is not the release's"
    [ -x "${tmp}/openalgo-ctl" ] || echo "openalgo-ctl cannot be run"
    for f in "${package}"/nginx/*; do cmp -s "$f" "${tmp}/tools/nginx/${f##*/}" || echo "${f##*/} is not the release's"; done
    cmp -s "${package}/nginx/openalgo-http.conf" "${tmp}/nginx/conf.d/openalgo.conf" || echo "nginx has the earlier conf.d/openalgo.conf"
    cmp -s "${package}/nginx/openalgo-proxy.conf" "${tmp}/nginx/snippets/openalgo-proxy.conf" || echo "nginx has the earlier proxy snippet"
}
# Whether every file is still 1.0.14's.
all_old() {
    local f
    while IFS= read -r f; do
        grep -q "^# 1.0.14's$" "$f" || return 1
    done < <(find "${tmp}/tools" "${tmp}/openalgo-ctl" "${tmp}/nginx" -type f)
}
on() { grep -q "image: ${repo_image}:$2@" "${tmp}/opt/$1/docker-compose.yaml" && [ -e "${tmp}/running/$1" ]; }
images() { find "${tmp}/docker/images" -type f -exec basename {} \; | sort | tr '\n' ' '; }

docker_host
if run update.sh --force && on one 1.0.15 && [ -z "$(not_new)" ] && called "reload nginx" \
    && [ "$(cat "${tmp}/tools/version")" = 1.0.15 ] && [ -z "$(find "${tmp}/cache" -name '*1.0.14*')" ] \
    && said "openalgo-ctl and the nginx files of this server: 1.0.15."; then
    ok "a Docker host's openalgo-ctl, shared file and nginx files follow its instances"
else
    bad "update.sh on a Docker host: $(not_new)"
fi
if [ "$(images)" = "sha256:1.0.14 sha256:1.0.15 " ]; then
    ok "the image before the update is kept for going back"
else
    bad "After one update the host has these images: $(images)"
fi

# Updated by 1.0.14's update.sh, which left them: the next run brings them.
docker_host
instance one 1.0.15 5000
if run update.sh --force && said "one: already" && [ -z "$(not_new)" ] && [ "$(images)" = "sha256:1.0.14 sha256:1.0.15 " ]; then
    ok "files left at the earlier version come with the next run, at the same version"
else
    bad "A host already at the version: $(not_new); images $(images)"
fi

# Without the release's files nothing is touched; an image that fails, or a
# version that does not answer, leaves them at the version that runs.
for how in "the release's package is not signed|release_files() { die 'The package is not signed.'; }|nothing was updated" \
    "the image is not signed|pull_image() { die 'The image is not signed.'; }|The image is not signed" \
    "the new version does not answer|BROKEN=1.0.15|rolled back to"; do
    IFS='|' read -r what settings reason <<< "$how"
    docker_host
    if ! THEN="$settings" run update.sh --force && on one 1.0.14 && all_old && said "$reason" \
        && ! grep -q "^remove" "${tmp}/calls"; then
        ok "${what}: the host's files and images stay as they were"
    else
        bad "Although ${what}, the host's files changed: $(find "${tmp}/tools" "${tmp}/nginx" -type f | wc -l) files, all old: $(all_old && echo yes || echo no)"
    fi
done

# A file that cannot be written, or that nginx refuses, puts back its set;
# the run says so, fails, and is finished by the next one.
full='eval "real_$(declare -f put_whole)"; put_whole() { case "$2" in *openalgo.conf.template) return 1 ;; esac; real_put_whole "$@"; }'
docker_host
if ! THEN="$full" run update.sh --force && on one 1.0.15 && all_old && said "stay as they were" \
    && said "were not all brought to 1.0.15" && run update.sh --force && [ -z "$(not_new)" ]; then
    ok "a full disk: the earlier openalgo-ctl and files are put back, the next run finishes"
else
    bad "A tool that could not be written: $(not_new)"
fi
refuses='nginx() { ! { [ "$1" = -t ] && [ ! -e "${T}/fixed" ] && ! grep -q "1.0.14" "${T}/nginx/conf.d/openalgo.conf"; }; }'
docker_host
if ! THEN="$refuses" run update.sh --force && on one 1.0.15 && grep -q "1.0.14" "${tmp}/nginx/conf.d/openalgo.conf" \
    && grep -q "1.0.14" "${tmp}/nginx/snippets/openalgo-proxy.conf" && said "the earlier ones were put back" \
    && [ -z "$(find "${tmp}/nginx" -name '.openalgo-before*')" ]; then
    ok "nginx refuses the new shared settings: the earlier ones are put back"
else
    bad "nginx refused the new shared settings, and has: $(not_new)"
fi

# Two instances, one of them rolled back: the other runs the new version,
# so the files are the new version's, and no image goes.
docker_host
instance two 1.0.14 5001
if ! THEN='wait_for_app() { [ "$1" = 5000 ] || ! grep -q "sha256:1.0.15" "${T}/docker/containers/two"; }' run update.sh --force \
    && on one 1.0.15 && on two 1.0.14 && [ -z "$(not_new)" ] && ! grep -q "^remove" "${tmp}/calls"; then
    ok "one of two instances rolled back: the files are the newer one's, no image is removed"
else
    bad "With one of two instances rolled back: $(not_new)"
fi

# An older release never replaces newer files.
docker_host
run update.sh --force || bad "The update before the older one failed."
instance two 1.0.13 5001
if run install-docker.sh --yes --domain three.example.com --version 1.0.14 && [ "$(cat "${tmp}/tools/version")" = 1.0.15 ] \
    && said "stay at 1.0.15, newer than 1.0.14"; then
    ok "an older release leaves the newer openalgo-ctl"
else
    bad "An older release replaced the newer openalgo-ctl."
fi

# With the package on the host too, openalgo-ctl is the package's, and a
# copy from before it would be found first.
docker_host
: > "${tmp}/package-ctl"
chmod +x "${tmp}/package-ctl"
if run update.sh --force && on one 1.0.15 && [ ! -e "${tmp}/openalgo-ctl" ] && [ ! -e "${tmp}/tools" ]; then
    ok "beside the package, the copies from before it go"
else
    bad "With the package installed, an older openalgo-ctl was left in its way."
fi

# A native update: the package brings openalgo-ctl and the files itself, so
# only what nginx reads follows, once the new version answers.
native='installed_version() { echo 1.0.14; }; download_deb() { echo "/x/$1"; }; dpkg-deb() { echo 1.0.15; }
    install_deb() { call "install_deb $1"; }; install_nginx_shared() { call shared; }'
mkdir -p "${tmp}/docker/containers"
existing
if THEN="$native" run update.sh --force && [ "$(tr '\n' ' ' < "${tmp}/calls" | grep -o 'install_deb .*')" = "install_deb /x/1.0.15 start main shared reload nginx " ]; then
    ok "a native update brings nginx's shared settings from the new package"
else
    bad "A native update left nginx's shared settings at the earlier version."
fi
: > "${tmp}/running/main"
if ! THEN="${native}; wait_for_app() { [ \"\$2\" != 300 ] || [ -e \"\${T}/back\" ] || { : > \"\${T}/back\"; return 1; }; }" run update.sh --force \
    && said "Rolled back to openalgo-server" && [ "$(grep -c '^shared$' "${tmp}/calls")" -eq 1 ]; then
    ok "a native update that is rolled back leaves them"
else
    bad "A native update that was rolled back changed nginx's shared settings."
fi

# Unless this run works from those copies (the package is older than they
# are): the rest of the run still needs them.
docker_host
: > "${tmp}/package-ctl"
chmod +x "${tmp}/package-ctl"
cp -R "${package}/." "${tmp}/tools/"
echo "${tmp}/tools/lib/common.sh" > "${tmp}/library"
if run install-docker.sh --yes --domain three.example.com && [ -e "${tmp}/running/three-example-com" ] && [ -e "${tmp}/tools/lib/common.sh" ]; then
    ok "a run that works from the copies keeps them"
else
    bad "install-docker.sh removed the files it was working from."
fi

# ---- Images: what an instance runs or would go back to, what any container
# uses and what the installers did not pull stay; the rest go.
docker_host
instance two 1.0.13 5001
rm "${tmp}/running/two"
image 1.0.10 "${repo_image}:1.0.10"
image 1.0.11 "${repo_image}:1.0.11"
image 1.0.12
echo "sha256:1.0.11" > "${tmp}/docker/containers/another"
id=own-build image 1.0.9 "${repo_image}:mine"
id=sha256:edge image 1.0.16 "${repo_image}:edge"
echo "${repo_image}:1.0.13@sha256:1.0.13" > "${tmp}/opt/two/.previous-image"
if run update.sh --force && on one 1.0.15 \
    && [ "$(images)" = "own-build sha256:1.0.11 sha256:1.0.13 sha256:1.0.14 sha256:1.0.15 sha256:edge " ] \
    && said "Removed the image of 1.0.10" && said "Removed the image of 1.0.12"; then
    ok "old images go; those in use, stopped, to go back to or not ours stay"
else
    bad "After the update the host has these images: $(images)"
fi
# The next update moves the one kept for going back on.
if THEN='latest_version() { echo 1.0.16; }' run update.sh --force && on one 1.0.16 && [ ! -e "${tmp}/docker/images/sha256:1.0.14" ] \
    && [ -e "${tmp}/docker/images/sha256:1.0.15" ]; then
    ok "the next update keeps the version before it instead"
else
    bad "After the next update the host has these images: $(images)"
fi
# When what is in use cannot be told, none goes.
docker_host
image 1.0.10 "${repo_image}:1.0.10"
if THEN='eval "known_$(declare -f compose)"; compose() { [ "$2" != config ] || return 1; known_compose "$@"; }' run update.sh --force \
    && said "Old images were left alone" && [ -e "${tmp}/docker/images/sha256:1.0.10" ]; then
    ok "no image goes when an instance's image cannot be told"
else
    bad "Images were removed although one instance's image was not known: $(images)"
fi

exit "$fail"
