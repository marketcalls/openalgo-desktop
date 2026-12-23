#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): an installer downloaded on its own, as
# the install guide has it, takes its shared file from the release it is
# about, never from master: the scripts run alone, with GitHub stood in for
# by a folder.
#
#   server/ci/test-release-files.sh

# The stand-ins' text is for them to expand.
# shellcheck disable=SC2016
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
install_dir="$(cd "${here}/../install" && pwd)"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
ok() { echo "ok: $1"; }
bad() { echo "::error::$1"; sed 's/^/  asked for: /' "${tmp}/urls"; sed 's/^/  said: /' "${tmp}/said"; fail=1; }

# curl answers from ${tmp}/web, dpkg-deb with the version its file says.
mkdir -p "${tmp}/bin" "${tmp}/alone"
cat > "${tmp}/bin/curl" <<'STUB'
#!/usr/bin/env bash
out="" url=""
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out="$2"; shift ;;
        -w | -m | --retry) shift ;;
        http*) url="$1" ;;
    esac
    shift
done
echo "$url" >> "${T}/urls"
[ ! -e "${T}/offline" ] || exit 6
case "$url" in
    */releases/latest) cat "${T}/latest" ;;
    *) cp "${T}/web/${url#https://raw.githubusercontent.com/marketcalls/openalgo-desktop/}" "$out" 2>/dev/null || exit 22 ;;
esac
STUB
printf '#!/usr/bin/env bash\n[ "$1 $3" = "-f Version" ] && cat "$2"\n' > "${tmp}/bin/dpkg-deb"
chmod +x "${tmp}/bin/curl" "${tmp}/bin/dpkg-deb"

# A release at <ref>: a shared file that says which it is and where it runs
# from, with <api>, and each script as a stand-in that needs <its api>.
release() {
    local dir="${tmp}/web/$1/server/install" f
    mkdir -p "${dir}/lib"
    printf 'OPENALGO_COMMON_API=%s\necho "shared file of %s for ${0##*/}: $*"\necho "at ${BASH_SOURCE[0]}"\nexit 0\n' "$2" "$1" > "${dir}/lib/common.sh"
    for f in "${install_dir}"/*.sh; do
        printf "# needs 'OPENALGO_COMMON_API=%s'\n" "$3" > "${dir}/${f##*/}"
        echo "echo \"script of $1: \$*\"; echo \"typed: \$(cat)\"" >> "${dir}/${f##*/}"
    done
}
api=$(sed -n 's/^OPENALGO_COMMON_API=//p' "${install_dir}/lib/common.sh")
release refs/tags/v1.0.14 5 5
release refs/tags/v2.0.0 "$api" "$api"
release refs/tags/v2.0.1 "$api" "$api"
release refs/tags/v2.0.2 "$((api + 1))" "$api"
release master "$api" "$api"
latest() { echo "https://github.com/marketcalls/openalgo-desktop/releases/tag/v$1" > "${tmp}/latest"; }

# <script> alone in a folder of its own, as wget leaves it.
alone() {
    local script="$1"
    shift
    rm -rf "${tmp:?}/alone"
    mkdir "${tmp}/alone"
    : > "${tmp}/urls"
    cp "${install_dir}/${script}" "${tmp}/alone/"
    echo "a line of input" | T="$tmp" PATH="${tmp}/bin:${PATH}" bash "${tmp}/alone/${script}" "$@" > "${tmp}/said" 2>&1
}
said() { grep -qF -- "$1" "${tmp}/said"; }
no_master() { ! grep -q master "${tmp}/urls"; }

scripts=()
for f in "${install_dir}"/*.sh; do scripts+=("${f##*/}"); done
latest 2.0.0
for script in "${scripts[@]}"; do
    if alone "$script" && said "shared file of refs/tags/v2.0.0 for ${script}" && no_master; then
        ok "${script} alone uses the latest release's shared file"
    else
        bad "${script} alone did not use the latest release's shared file."
    fi
done

for args in "--version 2.0.1" "--version v2.0.1" "--yes --deb ${tmp}/x.deb" "--deb ${tmp}/y.deb --version 2.0.1"; do
    echo 2.0.1 > "${tmp}/x.deb"
    echo 9.9.9 > "${tmp}/y.deb"
    # shellcheck disable=SC2086 # the words are the arguments
    if alone install.sh $args && said "shared file of refs/tags/v2.0.1" && no_master && ! grep -q latest "${tmp}/urls"; then
        ok "with ${args//"${tmp}/"/}, the shared file is that release's"
    else
        bad "With ${args}, the shared file is not 2.0.1's."
    fi
done

# It lies as in the source tree in a folder of root's own, so that what is
# looked for beside it is not found in /tmp.
alone install.sh || true
place=$(sed -n 's/^at //p' "${tmp}/said")
private="${place%/server/install/lib/common.sh}"
if [ "$private" != "$place" ] && [ "$(stat -c %a "$private")" = 700 ]; then
    ok "the download lies in a private folder, as in the source tree"
else
    bad "The shared file was put at ${place}, where others may put files beside it."
fi

# A release before this script (this one from master, not released yet): the
# whole of that release runs, with the arguments and the input it was given.
latest 1.0.14
if alone install.sh --domain algo.example.com --admin-password-stdin && no_master \
    && said "script of refs/tags/v1.0.14: --domain algo.example.com --admin-password-stdin" && said "typed: a line of input"; then
    ok "a release this script does not work with runs its own copy"
else
    bad "With 1.0.14 the latest release, its own install.sh was not run."
fi

# What cannot be had stops it, and master never stands in.
stops() {
    local what="$1" reason="$2"
    shift 2
    if ! alone "$@" && said "$reason" && said "nothing was changed" && no_master && ! said "script of" && ! said "shared file of refs"; then
        ok "${what}: it stops and says so"
    else
        bad "${what}: it went on, or did not say why it stopped."
    fi
}
latest 2.0.0
stops "a release without a server installer" "the server's first release is 1.0.14" install.sh --version 1.0.13
stops "a release whose files do not match" "Could not download a update.sh that works with OpenAlgo 2.0.2" update.sh --version 2.0.2
stops "a version that is no version" "Could not tell which OpenAlgo release" install.sh --version ../../master
echo "https://github.com/marketcalls/openalgo-desktop/releases" > "${tmp}/latest"
stops "no published release" "Could not tell which OpenAlgo release" install-docker.sh
latest 2.0.0
: > "${tmp}/offline"
stops "GitHub cannot be reached" "Could not tell which OpenAlgo release" change-domain.sh
rm "${tmp}/offline"

# Every script does it the same way, for the shared file as it is now.
: > "${tmp}/urls"
sed -n '/^common_sh()/,/^}/p' "${install_dir}/install.sh" > "${tmp}/said"
for script in "${scripts[@]}"; do
    if ! sed -n '/^common_sh()/,/^}/p' "${install_dir}/${script}" | cmp -s - "${tmp}/said" \
        || ! grep -qxF "common=\$(common_sh ${script} \"\$@\")" "${install_dir}/${script}"; then
        bad "${script} does not find its shared file as install.sh does."
    fi
done
if grep -q "'OPENALGO_COMMON_API=${api}'" "${tmp}/said" && [ "$(grep -o 'OPENALGO_COMMON_API=[0-9][0-9]*' "${tmp}/said" | sort -u)" = "OPENALGO_COMMON_API=${api}" ]; then
    ok "the scripts ask for the shared file's OPENALGO_COMMON_API (${api})"
else
    bad "The scripts and lib/common.sh differ in OPENALGO_COMMON_API."
fi

exit "$fail"
