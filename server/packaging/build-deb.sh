#!/usr/bin/env bash
# Builds openalgo-server_<version>_<arch>.deb from a release build of the
# server binary (docs/server-build.md, W8). Linux only; run by server.yml.
#
#   server/packaging/build-deb.sh <openalgo-server binary> <out dir>
#
# The architecture is the build machine's (dpkg --print-architecture) and
# the version src-tauri/Cargo.toml's. Depends lists only what Ubuntu 22.04
# and 24.04 and Debian 12 and 13 all ship; a library the binary needs
# outside that list stops the build.

set -euo pipefail

bin="${1:?give the openalgo-server binary}"
out="${2:?give the output folder}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
server="$(dirname "$here")"
repo="$(dirname "$server")"
arch=$(dpkg --print-architecture)
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "${repo}/src-tauri/Cargo.toml" | sed -n 1p)
[ -n "$version" ] || { echo "No version in src-tauri/Cargo.toml." >&2; exit 1; }

# The shared libraries the binary links, all from libc6, libgcc-s1 or
# libstdc++6 (the bundled DuckDB is C++).
allowed='^(libc\.so\.6|libm\.so\.6|libgcc_s\.so\.1|libstdc\+\+\.so\.6|libpthread\.so\.0|libdl\.so\.2|librt\.so\.1|ld-linux-(x86-64|aarch64)\.so\.[12])$'
needed=$(objdump -p "$bin" | awk '/NEEDED/ {print $2}')
if echo "$needed" | grep -Ev "$allowed"; then
    echo "The binary needs the libraries above, which the package's Depends does not cover." >&2
    exit 1
fi
# The newest glibc symbol version it uses is its libc6 floor.
glibc=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -n 1)

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
install -D -m 0755 "$bin" "${root}/usr/bin/openalgo-server"
install -D -m 0755 "${server}/install/openalgo-ctl" "${root}/usr/bin/openalgo-ctl"
install -D -m 0644 "${server}/install/lib/common.sh" "${root}/usr/share/openalgo-server/lib/common.sh"
install -D -m 0644 "${server}/systemd/openalgo@.service" "${root}/lib/systemd/system/openalgo@.service"
for f in "${server}"/nginx/*; do
    install -D -m 0644 "$f" "${root}/usr/share/openalgo-server/nginx/$(basename "$f")"
done
install -D -m 0644 "${repo}/docker-compose.yaml" "${root}/usr/share/openalgo-server/docker-compose.yaml"
doc="${root}/usr/share/doc/openalgo-server"
install -D -m 0644 "${here}/debian/copyright" "${doc}/copyright"
date=$(date -R -u -d "@${SOURCE_DATE_EPOCH:-$(git -C "$repo" log -1 --format=%ct 2>/dev/null || date +%s)}")
printf 'openalgo-server (%s) stable; urgency=medium\n\n  * Release %s, notes at\n    https://github.com/marketcalls/openalgo-desktop/releases/tag/v%s\n\n -- OpenAlgo <openalgo-desktop@users.noreply.github.com>  %s\n' \
    "$version" "$version" "$version" "$date" | gzip -9n > "${doc}/changelog.gz"
chmod 0644 "${doc}/changelog.gz"
install -D -m 0644 "${here}/debian/lintian-overrides" "${root}/usr/share/lintian/overrides/openalgo-server"

install -d -m 0755 "${root}/DEBIAN"
for script in postinst prerm postrm; do
    install -m 0755 "${here}/debian/${script}" "${root}/DEBIAN/${script}"
done
size=$(du -sk --exclude=DEBIAN "$root" | cut -f1)
cat > "${root}/DEBIAN/control" <<CONTROL
Package: openalgo-server
Version: ${version}
Architecture: ${arch}
Maintainer: OpenAlgo <openalgo-desktop@users.noreply.github.com>
Installed-Size: ${size}
Depends: libc6 (>= ${glibc}), libgcc-s1, libstdc++6, ca-certificates, adduser
Recommends: nginx, certbot, python3-certbot-nginx
Section: net
Priority: optional
Homepage: https://github.com/marketcalls/openalgo-desktop
Description: OpenAlgo trading platform for a Linux server
 OpenAlgo Desktop's server build: the same app, API and WebSocket feed as
 OpenAlgo web, run as a systemd service (openalgo@<instance>) behind nginx
 on your own domain. Install it with server/install/install.sh, which also
 sets up nginx, the certificate and the firewall.
CONTROL
(cd "$root" && find . -type f ! -path './DEBIAN/*' -printf '%P\0' | sort -z | xargs -0 md5sum) > "${root}/DEBIAN/md5sums"
chmod 0644 "${root}/DEBIAN/md5sums"

mkdir -p "$out"
deb="${out}/openalgo-server_${version}_${arch}.deb"
dpkg-deb --root-owner-group -Zxz --build "$root" "$deb" >/dev/null
echo "$deb"
