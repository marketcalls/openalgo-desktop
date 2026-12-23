#!/usr/bin/env bash
# CI (server.yml, server-install-smoke, Ubuntu rows): the native install as
# a trader runs it, on a fresh runner, with the CI package and a self-signed
# certificate (docs/server-build.md, W8, W9 and W12). Run as root.
#
#   server/ci/smoke-native.sh <openalgo-server .deb> [--rollback] [--scripted | --setup-link]
#
# By default install.sh first runs on a terminal, its questions answered as
# a trader answers them (yes to fail2ban) and SSH_CLIENT and SSH_CONNECTION
# unset as sudo leaves them, and the account is created on the site's setup
# form, as on OpenAlgo web. --rollback also proves update.sh puts the old version back
# when a new one does not start (about five minutes). --scripted installs
# with the account given (--admin-user, --admin-email,
# --admin-password-stdin) and proves the password reaches no log, process
# list or journal. --setup-link installs with --setup-link: the link is
# made before the first start, printed, kept out of every log, and the
# form needs it.

set -euo pipefail
deb="$(readlink -f "${1:?give the .deb}")"
shift
rollback="" scripted="" setup_link=""
for option in "$@"; do
    case "$option" in
        --rollback) rollback=--rollback ;;
        --scripted) scripted=--scripted ;;
        --setup-link) setup_link=--setup-link ;;
        *) echo "Unknown option ${option}." >&2; exit 2 ;;
    esac
done
# The account's password: random, by the rules the app holds it to.
password="Ci-$(head -c 18 /dev/urandom | base64 | tr -dc 'A-Za-z0-9')a1!"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
install_dir="${here}/../install"
domain=openalgo.ci.test
summary="${GITHUB_STEP_SUMMARY:-/dev/null}"
fail=0
bad() { echo "::error::$1"; fail=1; }
# Whether the journal holds the text on standard input. Through a file:
# grep -q stops at the first match, and under pipefail a journalctl still
# writing then fails the pipeline, so a match would read as none.
in_journal() {
    journalctl --no-pager -o cat > /tmp/journal.txt
    grep -qF -f - /tmp/journal.txt
}
step() { echo; echo "=== $1"; }
# Whether /api/v1/ping at <origin> answers the locked 503.
locked_at() {
    [ "$(curl -sk -o /dev/null -w '%{http_code}' -X POST -d '{}' -H 'Content-Type: application/json' "${1}/api/v1/ping")" = 503 ]
}
# The app answers its locked 503 on loopback (up to 60 s after a start).
wait_locked() {
    local i
    for ((i = 0; i < 30; i++)); do
        locked_at http://127.0.0.1:5000 && return 0
        sleep 2
    done
    return 1
}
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

step "install.sh refuses a package without the release workflow's signature"
# The CI package is signed by nobody: without --skip-verify install.sh
# refuses it, with no signature beside it and with a forged one, before the
# package is installed, using the pinned cosign it checked by its SHA-256.
unsigned=$(mktemp -d)
cp "$deb" "$unsigned/"
for forged in none bogus; do
    if [ "$forged" = bogus ]; then
        printf '{"mediaType":"application/vnd.dev.sigstore.bundle.v0.3+json"}\n' > "${unsigned}/$(basename "$deb").sigstore.json"
    fi
    rc=0
    "${install_dir}/install.sh" --yes --no-tls --deb "${unsigned}/$(basename "$deb")" --domain "$domain" > /tmp/unsigned.txt 2>&1 || rc=$?
    cat /tmp/unsigned.txt
    [ "$rc" != 0 ] || bad "install.sh installed an unsigned package (${forged} signature) without --skip-verify."
    grep -Eq "has no signature beside it|not signed by the OpenAlgo release workflow" /tmp/unsigned.txt \
        || bad "install.sh did not say why it refused the package (${forged} signature)."
    dpkg-query -W openalgo-server >/dev/null 2>&1 && bad "The unsigned package was installed (${forged} signature)."
done
rm -rf "$unsigned"
grep -q 'v3\.1\.7' <<< "$(/usr/local/lib/openalgo-server/cosign version 2>&1)" || bad "The pinned cosign is not installed."

step "install.sh, first run (--skip-verify: the CI package is signed by nobody)"
if [ -n "$scripted" ]; then
    # Every process's command line while it runs, best effort.
    ( while :; do ps -eo args= 2>/dev/null; sleep 0.2; done ) > /tmp/ps.txt &
    sampler=$!
    printf '%s' "$password" | "${install_dir}/install.sh" --yes --no-tls --skip-verify --deb "$deb" --domain "$domain" \
        --admin-user trader --admin-email trader@example.com --admin-password-stdin 2>&1 | tee /tmp/first.txt
    kill "$sampler"
    grep -q "The OpenAlgo account of main was created" /tmp/first.txt || bad "The scripted install did not create the account."
    grep -q "/setup#" /tmp/first.txt && bad "The scripted install printed a setup link."
    for where in /tmp/first.txt /tmp/ps.txt /var/log/openalgo-install; do
        grep -rqF -f <(printf '%s\n' "$password") "$where" && bad "The password is in ${where}."
    done
    printf '%s\n' "$password" | in_journal && bad "The password is in the journal."
elif [ -n "$setup_link" ]; then
    "${install_dir}/install.sh" --yes --no-tls --skip-verify --deb "$deb" --domain "$domain" --setup-link 2>&1 | tee /tmp/first.txt
    grep -Eq "https://${domain}/setup#[A-Za-z0-9_-]{43}" /tmp/first.txt || bad "The install did not print the setup link."
    grep -q "was made before the instance was started" /var/log/openalgo-install/install_*.log \
        || bad "The setup link was not made before the instance's first start."
else
    printf '%s\t%s\n' "time zone" y "one-time setup link" n "Set up fail2ban" y "Also ban addresses" y \
        "root can sign in" n > /tmp/answers.txt
    env -u SSH_CLIENT -u SSH_CONNECTION python3 "${here}/on-terminal.py" /tmp/answers.txt -- \
        "${install_dir}/install.sh" --no-tls --skip-verify --deb "$deb" --domain "$domain" 2>&1 | tee /tmp/first.txt
    grep -q "fail2ban is on" /tmp/first.txt || bad "The install did not set up fail2ban when asked to."
    fail2ban-client status sshd >/dev/null || bad "fail2ban's sshd jail is not running."
    grep -q "Open https://${domain}/setup now and create your OpenAlgo account" /tmp/first.txt \
        || bad "The install did not tell the trader to create the account on the site."
    grep -q "/setup#" /tmp/first.txt && bad "The default install printed a setup link."
    [ -e /var/lib/openalgo/main/setup-link ] && bad "The default install made the instance ask for a setup link."
fi
grep -q -- "--skip-verify" /var/log/openalgo-install/install_*.log || bad "The install log does not record --skip-verify."
systemctl is-active --quiet openalgo@main || bad "openalgo@main is not running."
[ "$(stat -c '%a %U:%G' /var/lib/openalgo/main)" = "700 openalgo:openalgo" ] \
    || bad "The data folder is $(stat -c '%a %U:%G' /var/lib/openalgo/main)."
ss -Hltn | awk '{print $4}' | grep -E ':(5000|8765)$' | while read -r addr; do
    case "$addr" in 127.0.0.1:*) ;; *) echo "::error::The app listens on ${addr}, beyond loopback."; exit 1 ;; esac
done || fail=1
if dpkg-deb -f "$deb" Depends | grep -Ei 'gtk|webkit|x11|wayland|libgl'; then bad "The package depends on a GUI library."; fi

step "The proxy's secret: root only, sent by nginx, a credential of the unit"
[ "$(stat -c '%a %U' /etc/openalgo/proxy)" = "700 root" ] || bad "/etc/openalgo/proxy is $(stat -c '%a %U' /etc/openalgo/proxy)."
for f in /etc/openalgo/proxy/main.secret /etc/openalgo/proxy/main.nginx; do
    [ "$(stat -c '%a %U' "$f")" = "600 root" ] || bad "${f} is $(stat -c '%a %U' "$f" 2>/dev/null || echo missing)."
done
grep -Eqx '[0-9a-f]{64}' /etc/openalgo/proxy/main.secret || bad "The secret is not 64 hex digits."
[ "$(grep -c 'include /etc/openalgo/proxy/main.nginx;' /etc/nginx/sites-available/openalgo-main)" = 5 ] \
    || bad "The site does not send the secret from every proxied location."
pid=$(systemctl show openalgo@main -p MainPID --value)
grep -q -- '--proxy-secret-file /run/credentials/openalgo@main.service/proxy-secret' <<< "$(tr '\0' ' ' < "/proc/${pid}/cmdline")" \
    || bad "The app does not read the secret from its credential: $(tr '\0' ' ' < "/proc/${pid}/cmdline")"
grep -q "$(cat /etc/openalgo/proxy/main.secret)" "/proc/${pid}/cmdline" && bad "The secret is on the app's command line."
grep -q "$(cat /etc/openalgo/proxy/main.secret)" "/proc/${pid}/environ" && bad "The secret is in the app's environment."

step "One instance cannot see another's data or credential"
install -d -m 0700 -o openalgo -g openalgo /var/lib/openalgo/ci-other
systemctl restart openalgo@main
# Read the app's own view, not the moment between fork and exec: the
# unit is Type=exec, and the app answers once it runs.
wait_locked || bad "openalgo@main did not answer after a restart."
pid=$(systemctl show openalgo@main -p MainPID --value)
seen=$(nsenter -t "$pid" -m ls -A /var/lib/openalgo | tr '\n' ' ')
if [ "$seen" != "main " ]; then
    bad "openalgo@main sees ${seen}in /var/lib/openalgo, not only its own folder."
    nsenter -t "$pid" -m findmnt -R /var/lib/openalgo || true
fi
seen=$(nsenter -t "$pid" -m ls -A /run/credentials | tr '\n' ' ')
[ "$seen" = "openalgo@main.service " ] || bad "openalgo@main sees ${seen}in /run/credentials, not only its own."
rmdir /var/lib/openalgo/ci-other

step "systemd-analyze security"
systemd-analyze security openalgo@main.service --no-pager | tee /tmp/analyze.txt
score=$(sed -n 's/.*Overall exposure level for openalgo@main.service: \([0-9.]*\).*/\1/p' /tmp/analyze.txt)
echo "systemd-analyze security openalgo@main: ${score} ($(lsb_release -ds 2>/dev/null || true))" | tee -a "$summary"
awk -v s="$score" 'BEGIN { exit !(s != "" && s <= 2.5) }' || bad "The unit's exposure is ${score:-unknown}, above 2.5."
systemctl show openalgo@main -p User -p NoNewPrivileges -p ProtectSystem -p ProtectHome -p PrivateTmp \
    -p CapabilityBoundingSet -p RestrictAddressFamilies -p MemoryDenyWriteExecute -p BindPaths \
    -p TimeoutStopUSec -p Restart -p LimitNOFILE -p UMask -p MemoryMax -p Type | tee /tmp/show.txt
for want in 'User=openalgo' 'NoNewPrivileges=yes' 'ProtectSystem=strict' 'ProtectHome=yes' 'PrivateTmp=yes' \
    'CapabilityBoundingSet=$' 'MemoryDenyWriteExecute=yes' 'TimeoutStopUSec=50s' 'Restart=on-failure' 'LimitNOFILE=65536' \
    'MemoryMax=3221225472' 'BindPaths=/var/lib/openalgo/main' 'Type=exec'; do
    grep -qE "^${want}" /tmp/show.txt || bad "The unit lacks ${want}."
done
# systemctl show prints LoadCredential as [unprintable] (systemd 255), so
# the unit's text and the credential the running instance got are checked.
grep -qx 'LoadCredential=proxy-secret:/etc/openalgo/proxy/%i.secret' <<< "$(systemctl cat openalgo@main)" \
    || bad "The unit lacks LoadCredential=proxy-secret:/etc/openalgo/proxy/%i.secret."
cmp -s /etc/openalgo/proxy/main.secret /run/credentials/openalgo@main.service/proxy-secret \
    || bad "The running instance's credential is not /etc/openalgo/proxy/main.secret."

step "The site, the headers and the app"
"${here}/web-checks.sh" "$domain" 5000 || fail=1

step "install.sh, second run: nothing changes"
before=$(md5sum /etc/nginx/sites-available/openalgo-main /etc/openalgo/main.conf /etc/openalgo/main.domain /etc/openalgo/proxy/main.secret)
"${install_dir}/install.sh" --yes --no-tls --skip-verify --deb "$deb" --domain "$domain" 2>&1 | tee /tmp/second.txt
grep -q "Nothing changed" /tmp/second.txt || bad "The second run did not say nothing changed."
[ "$before" = "$(md5sum /etc/nginx/sites-available/openalgo-main /etc/openalgo/main.conf /etc/openalgo/main.domain /etc/openalgo/proxy/main.secret)" ] \
    || bad "The second run changed the site or the instance's files."
if [ -n "$scripted" ]; then
    grep -q "already exists; nothing about it was changed" /tmp/second.txt || bad "The second run did not say the account was left as it was."
elif [ -z "$setup_link" ]; then
    grep -q "/setup#" /tmp/second.txt && bad "The second default run printed a setup link."
fi

step "openalgo-ctl"
openalgo-ctl list
openalgo-ctl status main | tee /tmp/status.txt
grep -q "locked until you sign in" /tmp/status.txt || bad "openalgo-ctl status does not say the instance waits for a sign-in."

step "The account over HTTPS, two-factor sign-in off"
link=""
if [ -n "$setup_link" ]; then
    # The second run (without --setup-link) still found the instance asking
    # for its link and replaced the first run's; the newest is the one.
    link=$(grep -Eo "https://${domain}/setup#[A-Za-z0-9_-]{43}" /tmp/second.txt | tail -n 1)
    old=$(grep -Eo "https://${domain}/setup#[A-Za-z0-9_-]{43}" /tmp/first.txt | tail -n 1)
    [ -n "$link" ] && [ "$link" != "$old" ] || bad "The second run did not print a new setup link."
    for where in /var/log/openalgo-install /var/log/nginx; do
        grep -rqF -- "${link#*#}" "$where" && bad "The setup link's token is in ${where}."
    done
    printf '%s\n' "${link#*#}" | in_journal && bad "The setup link's token is in the journal."
fi
[ -z "$scripted" ] || link=--exists
"${here}/account-checks.sh" "$domain" "$password" "$link" || fail=1
rc=0
openalgo-ctl setup-link main > /tmp/link.txt 2>&1 || rc=$?
# 3 is "the account exists", the code the installers read (never the text).
[ "$rc" = 3 ] || bad "openalgo-ctl setup-link for an account that exists exited ${rc}, not 3."
grep -q "already exists" /tmp/link.txt || bad "openalgo-ctl setup-link did not say the account exists: $(cat /tmp/link.txt)"

step "systemctl stop within 60 s"
start=$(date +%s)
systemctl stop openalgo@main
took=$(( $(date +%s) - start ))
echo "Stopped in ${took} s" | tee -a "$summary"
[ "$took" -le 60 ] || bad "systemctl stop took ${took} s."
[ "$(systemctl show openalgo@main -p Result --value)" = success ] || bad "The stop was not clean: $(systemctl show openalgo@main -p Result --value)."
systemctl start openalgo@main

step "update.sh refuses an unsigned package"
rc=0
"${install_dir}/update.sh" --deb "$deb" --force > /tmp/unsigned.txt 2>&1 || rc=$?
cat /tmp/unsigned.txt
[ "$rc" != 0 ] || bad "update.sh installed an unsigned package without --skip-verify."
grep -q "has no signature beside it" /tmp/unsigned.txt || bad "update.sh did not say why it refused the package."

step "update.sh to the same build, from an install made before the proxy's secret"
# An earlier install: no secret, and a site that does not send it. The
# running instance keeps the credential it started with.
rm -f /etc/openalgo/proxy/main.secret /etc/openalgo/proxy/main.nginx
sed -i '/include \/etc\/openalgo\/proxy\/main.nginx;/d' /etc/nginx/sites-available/openalgo-main
nginx -t && systemctl reload nginx
"${install_dir}/update.sh" --deb "$deb" --force --skip-verify || bad "update.sh to the same build failed."
locked_at http://127.0.0.1:5000 || bad "The instance is not answering after update.sh."
locked_at "https://${domain}" || bad "The instance is not answering through nginx after update.sh."
grep -Eqx '[0-9a-f]{64}' /etc/openalgo/proxy/main.secret || bad "update.sh did not make the proxy's secret."
[ "$(grep -c 'include /etc/openalgo/proxy/main.nginx;' /etc/nginx/sites-available/openalgo-main)" = 5 ] \
    || bad "update.sh did not make the site send the proxy's secret."
[ -z "$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -name '*_update')" ] \
    || bad "update.sh kept its backup after the instance came up (REL-02: it lives only for the update)."

step "update.sh to an older version: refused, nothing stopped"
older=$(mktemp -d)
dpkg-deb -R "$deb" "${older}/root"
sed -i 's/^Version: .*/Version: 0.0.1/' "${older}/root/DEBIAN/control"
dpkg-deb --root-owner-group --build "${older}/root" "${older}/openalgo-server_0.0.1_$(dpkg --print-architecture).deb" >/dev/null
started=$(systemctl show openalgo@main -p ActiveEnterTimestampMonotonic --value)
backups=$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d | wc -l)
rc=0
"${install_dir}/update.sh" --deb "${older}/openalgo-server_0.0.1_$(dpkg --print-architecture).deb" --force --skip-verify || rc=$?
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
newest=$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -type d -printf '%f\n' | sort -r | sed -n 1p)
[ "${newest#2020}" = "$newest" ] || bad "The new backup is not the newest kept (${newest})."
systemctl is-active --quiet openalgo@main || bad "openalgo-ctl backup left the instance stopped."

step "change-domain.sh: a move that fails puts the old domain back"
moved=moved.ci.test
grep -q " ${moved}\$" /etc/hosts || echo "127.0.0.1 ${moved}" >> /etc/hosts
# The service does not start while nginx's site is the new domain's.
install -d /etc/systemd/system/openalgo@.service.d
cat > /etc/systemd/system/openalgo@.service.d/ci-refuse-move.conf <<UNIT
[Service]
ExecStartPre=+/bin/sh -c '! grep -q ${moved} /etc/nginx/sites-available/openalgo-main'
UNIT
systemctl daemon-reload
rc=0
"${install_dir}/change-domain.sh" main --domain "$moved" --yes --no-tls --force > /tmp/move.txt 2>&1 || rc=$?
cat /tmp/move.txt
[ "$rc" = 1 ] || bad "A move whose start failed exited ${rc}, not 1."
grep -q "main serves ${domain} as before" /tmp/move.txt || bad "The failed move did not say that ${domain} is served as before."
[ "$(cat /etc/openalgo/main.domain)" = "$domain" ] || bad "The failed move left another domain in main.domain."
locked_at "https://${domain}" || bad "The old domain does not answer after a move that failed."
rm /etc/systemd/system/openalgo@.service.d/ci-refuse-move.conf
systemctl daemon-reload

step "change-domain.sh: to a new domain and back"
for to in "$moved" "$domain"; do
    "${install_dir}/change-domain.sh" main --domain "$to" --yes --no-tls --force || bad "change-domain.sh to ${to} failed."
    locked_at "https://${to}" || bad "The instance does not answer on ${to} after the move."
    [ "$(cat /etc/openalgo/main.domain)" = "$to" ] || bad "main.domain does not say ${to}."
done
locked_at "https://${moved}" && bad "The domain the instance moved away from still answers."
[ -f "/etc/nginx/sites-available/openalgo-main.${domain}.bak" ] || bad "The first site was not kept."

step "openalgo-ctl cloudflare: the visitor from Cloudflare's addresses, and from no other"
"${here}/check-cloudflare.sh" main "$domain" || fail=1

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
    "${install_dir}/update.sh" --deb "${broken}/openalgo-server_999.0.0_$(dpkg --print-architecture).deb" --force --skip-verify || rc=$?
    [ "$rc" = 1 ] || bad "update.sh to a broken build exited ${rc}, not 1."
    [ "$(dpkg-query -W -f='${Version}' openalgo-server)" = "$have" ] || bad "The package was not rolled back to ${have}."
    locked_at http://127.0.0.1:5000 || bad "The instance is not answering after the rollback."
    [ -z "$(find /var/backups/openalgo/main -mindepth 1 -maxdepth 1 -name '*_update')" ] \
        || bad "update.sh kept its backup after the rollback came up."
fi

# Last while the app runs: the failed webhook calls count against this
# address. check-host.sh's other checks follow in a step of their own, with
# the package removed.
if wait_locked; then
    "${here}/check-host.sh" bursts "$domain" || fail=1
else
    bad "The instance does not answer before the burst check."
fi

step "apt remove keeps the data"
DEBIAN_FRONTEND=noninteractive apt-get remove -y -q openalgo-server
systemctl is-active --quiet openalgo@main && bad "openalgo@main still runs after the package was removed."
[ -d /var/lib/openalgo/main ] || bad "Removing the package deleted the data."

if [ "$fail" -ne 0 ]; then
    journalctl -u 'openalgo@*' -n 200 --no-pager || true
fi
exit "$fail"
