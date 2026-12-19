#!/usr/bin/env bash
# CI (server.yml, server-install-smoke, Debian rows): the package on Debian
# 12 or 13, in a debian container on an Ubuntu runner, since GitHub has no
# Debian runners (docs/server-build.md, W12). No systemd here: the package
# installs with no GUI library, and the binary serves, answers locked,
# passes its own healthcheck and stops cleanly on SIGTERM as the service
# user. systemd, nginx and the firewall are proven on the Ubuntu rows.
#
#   server/ci/smoke-deb-container.sh <openalgo-server .deb>

set -euo pipefail
deb="$(readlink -f "${1:?give the .deb}")"
fail=0
bad() { echo "::error::$1"; fail=1; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends "$deb"
if dpkg-query -W -f='${Package}\n' | grep -Ei '^(libgtk|libwebkit|libjavascriptcore|libsoup|libx11|libxcb|libwayland|libgl1|libegl|libgdk|libcairo|libpango)'; then
    bad "Installing the package brought in GUI libraries (above)."
fi
apt-get install -y -q --no-install-recommends curl
# shellcheck disable=SC1091
. /etc/os-release
echo "${PRETTY_NAME}: openalgo-server $(dpkg-query -W -f='${Version}' openalgo-server)"
[ "$(stat -c '%a %U:%G' /var/lib/openalgo)" = "700 openalgo:openalgo" ] || bad "/var/lib/openalgo is $(stat -c '%a %U:%G' /var/lib/openalgo)."
openalgo-ctl --help >/dev/null || bad "openalgo-ctl does not run."

install -d -o openalgo -g openalgo -m 0700 /var/lib/openalgo/ci
setpriv --reuid=openalgo --regid=openalgo --init-groups \
    openalgo-server serve --data /var/lib/openalgo/ci --http 127.0.0.1:5000 --ws 127.0.0.1:8765 &
pid=$!
for _ in $(seq 1 60); do
    openalgo-server status --health >/dev/null 2>&1 && break
    sleep 2
done
openalgo-server status --health || bad "The healthcheck failed."
code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' -d '{}' http://127.0.0.1:5000/api/v1/ping || true)
[ "$code" = 503 ] || bad "/api/v1/ping answered ${code}, not the locked 503."

kill -TERM "$pid"
for _ in $(seq 1 45); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
if kill -0 "$pid" 2>/dev/null; then
    bad "The server did not stop within 45 s of SIGTERM."
    kill -KILL "$pid" || true
fi
rc=0
wait "$pid" || rc=$?
[ "$rc" = 0 ] || bad "The server exited ${rc} after SIGTERM."
openalgo-server status --health >/dev/null 2>&1 && bad "The healthcheck passes with the server stopped."
exit "$fail"
