#!/usr/bin/env bash
# CI (server.yml, server-install-smoke, Ubuntu rows): the native install as
# a trader runs it, on a fresh runner, with the CI package and a self-signed
# certificate (docs/server-build.md, W8, W9 and W12). Run as root.
#
#   server/ci/smoke-native.sh <openalgo-server .deb> [--rollback]
#
# --rollback also proves update.sh puts the old version back when a new
# one does not start (about five minutes).

set -euo pipefail
deb="$(readlink -f "${1:?give the .deb}")"
rollback="${2:-}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
install_dir="${here}/../install"
domain=openalgo.ci.test
summary="${GITHUB_STEP_SUMMARY:-/dev/null}"
fail=0
bad() { echo "::error::$1"; fail=1; }
step() { echo; echo "=== $1"; }
# shellcheck source=pending-proxy.sh
# shellcheck source-path=SCRIPTDIR source=pending-proxy.sh
. "${here}/pending-proxy.sh"

grep -q " ${domain}\$" /etc/hosts || echo "127.0.0.1 ${domain}" >> /etc/hosts

unpacked=$(mktemp -d)
dpkg-deb -x "$deb" "$unpacked"
if proxy_flag_pending "${unpacked}/usr/bin/openalgo-server"; then
    install -d /etc/systemd/system/openalgo@.service.d
    # systemd, not the shell, expands ${HTTP_PORT} and ${WS_PORT}.
    cat > /etc/systemd/system/openalgo@.service.d/ci-pending-proxy.conf <<'UNIT'
[Service]
ExecStart=
ExecStart=/usr/bin/openalgo-server serve --data /var/lib/openalgo/%i --http 127.0.0.1:${HTTP_PORT} --ws 127.0.0.1:${WS_PORT}
UNIT
fi

step "Ports 80 and 443 free for nginx (the runner's own listeners stopped)"
"${here}/free-web-ports.sh"

step "install.sh, first run"
"${install_dir}/install.sh" --yes --no-tls --deb "$deb" --domain "$domain"
systemctl is-active --quiet openalgo@main || bad "openalgo@main is not running."
[ "$(stat -c '%a %U:%G' /var/lib/openalgo/main)" = "700 openalgo:openalgo" ] \
    || bad "The data folder is $(stat -c '%a %U:%G' /var/lib/openalgo/main)."
ss -Hltn | awk '{print $4}' | grep -E ':(5000|8765)$' | while read -r addr; do
    case "$addr" in 127.0.0.1:*) ;; *) echo "::error::The app listens on ${addr}, beyond loopback."; exit 1 ;; esac
done || fail=1
if dpkg-deb -f "$deb" Depends | grep -Ei 'gtk|webkit|x11|wayland|libgl'; then bad "The package depends on a GUI library."; fi

step "systemd-analyze security"
systemd-analyze security openalgo@main.service --no-pager | tee /tmp/analyze.txt
score=$(sed -n 's/.*Overall exposure level for openalgo@main.service: \([0-9.]*\).*/\1/p' /tmp/analyze.txt)
echo "systemd-analyze security openalgo@main: ${score} ($(lsb_release -ds 2>/dev/null || true))" | tee -a "$summary"
awk -v s="$score" 'BEGIN { exit !(s != "" && s <= 2.5) }' || bad "The unit's exposure is ${score:-unknown}, above 2.5."
systemctl show openalgo@main -p User -p NoNewPrivileges -p ProtectSystem -p ProtectHome -p PrivateTmp \
    -p CapabilityBoundingSet -p RestrictAddressFamilies -p MemoryDenyWriteExecute -p ReadWritePaths \
    -p TimeoutStopUSec -p Restart -p LimitNOFILE -p UMask | tee /tmp/show.txt
for want in 'User=openalgo' 'NoNewPrivileges=yes' 'ProtectSystem=strict' 'ProtectHome=yes' 'PrivateTmp=yes' \
    'CapabilityBoundingSet=$' 'MemoryDenyWriteExecute=yes' 'TimeoutStopUSec=50s' 'Restart=on-failure' 'LimitNOFILE=65536'; do
    grep -qE "^${want}" /tmp/show.txt || bad "The unit lacks ${want}."
done

step "The site, the headers and the app"
"${here}/web-checks.sh" "$domain" 5000 || fail=1

step "install.sh, second run: nothing changes"
before=$(md5sum /etc/nginx/sites-available/openalgo-main /etc/openalgo/main.conf /etc/openalgo/main.domain)
"${install_dir}/install.sh" --yes --no-tls --deb "$deb" --domain "$domain" 2>&1 | tee /tmp/second.txt
grep -q "Nothing changed" /tmp/second.txt || bad "The second run did not say nothing changed."
[ "$before" = "$(md5sum /etc/nginx/sites-available/openalgo-main /etc/openalgo/main.conf /etc/openalgo/main.domain)" ] \
    || bad "The second run changed the site or the instance's files."

step "openalgo-ctl"
openalgo-ctl list
openalgo-ctl status main | tee /tmp/status.txt
grep -q "locked until you sign in" /tmp/status.txt || bad "openalgo-ctl status does not say the instance waits for a sign-in."

step "systemctl stop within 60 s"
start=$(date +%s)
systemctl stop openalgo@main
took=$(( $(date +%s) - start ))
echo "Stopped in ${took} s" | tee -a "$summary"
[ "$took" -le 60 ] || bad "systemctl stop took ${took} s."
[ "$(systemctl show openalgo@main -p Result --value)" = success ] || bad "The stop was not clean: $(systemctl show openalgo@main -p Result --value)."
systemctl start openalgo@main

step "update.sh to the same build"
"${install_dir}/update.sh" --deb "$deb" --force || bad "update.sh to the same build failed."
curl -s -o /dev/null -w '%{http_code}\n' -X POST -d '{}' -H 'Content-Type: application/json' http://127.0.0.1:5000/api/v1/ping \
    | grep -qx 503 || bad "The instance is not answering after update.sh."
[ -n "$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d)" ] || bad "update.sh left no backup."

step "update.sh to an older version: refused, nothing stopped"
older=$(mktemp -d)
dpkg-deb -R "$deb" "${older}/root"
sed -i 's/^Version: .*/Version: 0.0.1/' "${older}/root/DEBIAN/control"
dpkg-deb --root-owner-group --build "${older}/root" "${older}/openalgo-server_0.0.1_$(dpkg --print-architecture).deb" >/dev/null
started=$(systemctl show openalgo@main -p ActiveEnterTimestampMonotonic --value)
backups=$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d | wc -l)
rc=0
"${install_dir}/update.sh" --deb "${older}/openalgo-server_0.0.1_$(dpkg --print-architecture).deb" --force || rc=$?
[ "$rc" = 1 ] || bad "update.sh to an older version exited ${rc}, not 1."
[ "$(dpkg-query -W -f='${Version}' openalgo-server)" != 0.0.1 ] || bad "update.sh installed an older version."
[ "$(systemctl show openalgo@main -p ActiveEnterTimestampMonotonic --value)" = "$started" ] || bad "update.sh restarted the instance for an older version."
[ "$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d | wc -l)" = "$backups" ] || bad "update.sh made a backup for an older version."
rm -rf "$older"

step "openalgo-ctl backup keeps the newest 5"
for stamp in 20200101_000001 20200101_000002 20200101_000003 20200101_000004 20200101_000005 20200101_000006; do
    install -d -m 0700 "/var/backups/openalgo/main/${stamp}"
done
openalgo-ctl backup main </dev/null || bad "openalgo-ctl backup failed."
kept=$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d | wc -l)
[ "$kept" = 5 ] || bad "openalgo-ctl backup left ${kept} backups, not 5."
[ ! -e /var/backups/openalgo/main/20200101_000001 ] || bad "The oldest backup was kept."
newest=$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d -printf '%f\n' | sort -r | head -n 1)
[ "${newest#2020}" = "$newest" ] || bad "The new backup is not the newest kept (${newest})."
systemctl is-active --quiet openalgo@main || bad "openalgo-ctl backup left the instance stopped."

if [ "$rollback" = --rollback ]; then
    step "update.sh to a build that does not start: rolled back"
    have=$(dpkg-query -W -f='${Version}' openalgo-server)
    broken=$(mktemp -d)
    dpkg-deb -R "$deb" "${broken}/root"
    printf '#!/bin/sh\nexit 1\n' > "${broken}/root/usr/bin/openalgo-server"
    sed -i 's/^Version: .*/Version: 999.0.0/' "${broken}/root/DEBIAN/control"
    (cd "${broken}/root" && find . -type f ! -path './DEBIAN/*' -printf '%P\0' | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
    dpkg-deb --root-owner-group --build "${broken}/root" "${broken}/openalgo-server_999.0.0_$(dpkg --print-architecture).deb" >/dev/null
    rc=0
    "${install_dir}/update.sh" --deb "${broken}/openalgo-server_999.0.0_$(dpkg --print-architecture).deb" --force || rc=$?
    [ "$rc" = 1 ] || bad "update.sh to a broken build exited ${rc}, not 1."
    [ "$(dpkg-query -W -f='${Version}' openalgo-server)" = "$have" ] || bad "The package was not rolled back to ${have}."
    curl -s -o /dev/null -w '%{http_code}\n' -X POST -d '{}' -H 'Content-Type: application/json' http://127.0.0.1:5000/api/v1/ping \
        | grep -qx 503 || bad "The instance is not answering after the rollback."
fi

step "apt remove keeps the data"
DEBIAN_FRONTEND=noninteractive apt-get remove -y -q openalgo-server
systemctl is-active --quiet openalgo@main && bad "openalgo@main still runs after the package was removed."
[ -d /var/lib/openalgo/main ] || bad "Removing the package deleted the data."

if [ "$fail" -ne 0 ]; then
    journalctl -u 'openalgo@*' -n 200 --no-pager || true
fi
exit "$fail"
