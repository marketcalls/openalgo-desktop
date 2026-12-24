#!/usr/bin/env bash
# CI (server.yml, server-install-smoke and server-web-scan): what the
# installers do to the host itself (docs/server-build.md, "Security on the
# open internet"). Run as root.
#
#   server/ci/check-host.sh prepare [--ufw-ssh-only]
#       Before the installer: the runner's apt timers get a date in 2099, so
#       turning them on (as the installer does) starts no package run that
#       would hold apt's lock during the rest of the job. They stay enabled.
#       --ufw-ssh-only turns ufw on with only SSH let in, as many VPS images
#       come, so the installer must open HTTP and HTTPS itself before it
#       asks for a certificate.
#
#   server/ci/check-host.sh check <domain> <native|docker> [--fail2ban]
#       After an install with --yes: automatic security updates (security
#       archive only, no reboot, needrestart keeps OpenAlgo and Docker
#       running), the kernel settings applied, the journal capped, SSH and
#       forwarding untouched, the firewall, and nginx (server_tokens off,
#       the sign-in limit live and not spent by cross-site requests, HTTP/2,
#       the limits on the API, pages and webhooks not below the app's), and
#       in every install log the firewall set up before the certificate.
#       --fail2ban turns fail2ban on as a trader answering yes does and
#       checks the jails and the sign-in filter against a real log line.
#       Native: also passes with the package removed, as smoke-native.sh
#       leaves it. Docker: with the bursts below, since the app still runs.
#
#   server/ci/check-host.sh bursts <domain>
#       With the app running: 60 webhook requests at once, and 60 of a page's
#       files, all reach the app.

# `ok` only prints, so `test && ok || bad` cannot run both.
# shellcheck disable=SC2015
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail=0
bad() { echo "::error::$1"; fail=1; }
ok() { echo "ok: $1"; }
step() { echo; echo "=== $1"; }

prepare() {
    local timer
    for timer in apt-daily.timer apt-daily-upgrade.timer; do
        install -d "/etc/systemd/system/${timer}.d"
        printf '[Timer]\nOnCalendar=\nOnCalendar=2099-01-01\nPersistent=false\nRandomizedDelaySec=0\n' \
            > "/etc/systemd/system/${timer}.d/zz-ci-quiet.conf"
    done
    systemctl daemon-reload
    if [ "${1:-}" = --ufw-ssh-only ]; then
        ufw default deny incoming
        ufw default allow outgoing
        ufw allow OpenSSH || ufw allow 22/tcp
        ufw --force enable
        ufw status verbose
    fi
}

# Let's Encrypt reaches the server on port 80, so in every install log the
# firewall step comes before the certificate step.
# The first line of <file> matching the extended regex <pattern>, or nothing.
# (A grep without a match fails the pipeline, which set -e would end on.)
first_line() {
    awk -v re="$2" '$0 ~ re {print NR; exit}' "$1"
}

check_firewall_first() {
    local log fw cert seen=0
    step "The firewall opens HTTP and HTTPS before the certificate"
    for log in "${OPENALGO_INSTALL_LOGS:-/var/log/openalgo-install}"/install*.log; do
        [ -f "$log" ] || continue
        cert=$(first_line "$log" "self-signed certificate for|Getting a certificate for|^Certificate for .*: already there")
        if [ -z "$cert" ]; then
            echo "$(basename "$log"): stopped before the certificate step"
            continue
        fi
        seen=1
        fw=$(first_line "$log" "^Firewall: only SSH, HTTP and HTTPS in")
        if [ -n "$fw" ] && [ "$fw" -lt "$cert" ]; then
            ok "$(basename "$log"): firewall (line ${fw}) before the certificate (line ${cert})"
        else
            bad "$(basename "$log"): the certificate (line ${cert}) comes before the firewall (line ${fw:-none})."
        fi
    done
    [ "$seen" -eq 1 ] || bad "No install log in ${OPENALGO_INSTALL_LOGS:-/var/log/openalgo-install} reached the certificate step."
    grep -Eq "^Nginx Full +ALLOW" /tmp/ufw.txt && ok "ufw lets HTTP and HTTPS in" || bad "ufw does not let HTTP and HTTPS in (Nginx Full)."
}

check_updates() {
    local origins line
    step "Automatic security updates"
    grep -q 'ok installed' <<< "$(dpkg-query -W -f='${Status}' unattended-upgrades 2>/dev/null)" \
        && ok "unattended-upgrades is installed" || bad "unattended-upgrades is not installed."
    apt-config dump > /tmp/apt-config.txt
    grep -qx 'APT::Periodic::Unattended-Upgrade "1";' /tmp/apt-config.txt || bad "APT::Periodic::Unattended-Upgrade is not 1."
    grep -qx 'APT::Periodic::Update-Package-Lists "1";' /tmp/apt-config.txt || bad "APT::Periodic::Update-Package-Lists is not 1."
    grep -qx 'Unattended-Upgrade::Automatic-Reboot "false";' /tmp/apt-config.txt || bad "Automatic reboots are not off."
    grep -q '^Unattended-Upgrade::Allowed-Origins:: ' /tmp/apt-config.txt && bad "Allowed-Origins still lists: $(grep '^Unattended-Upgrade::Allowed-Origins:: ' /tmp/apt-config.txt | tr '\n' ' ')"
    origins=$(grep '^Unattended-Upgrade::Origins-Pattern:: ' /tmp/apt-config.txt || true)
    [ -n "$origins" ] || bad "No Origins-Pattern is set."
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        grep -Eq -- '-security|label=Debian-Security' <<< "$line" || bad "An origin that is not a security archive: ${line}"
    done <<< "$origins"
    # What unattended-upgrade itself reads from those settings.
    line=$(timeout 180 unattended-upgrade --dry-run --debug 2>&1 | grep 'Allowed origins are' | sed -n 1p || true)
    echo "$line"
    if [ -z "$line" ]; then
        bad "unattended-upgrade --dry-run did not list its origins."
    elif echo "${line#*Allowed origins are: }" | sed 's/, /\n/g' | grep -Ev -- '-security|Debian-Security'; then
        bad "unattended-upgrade would install from an archive other than security."
    fi
    for timer in apt-daily.timer apt-daily-upgrade.timer; do
        systemctl is-enabled --quiet "$timer" && systemctl is-active --quiet "$timer" \
            && ok "${timer} enabled and active" || bad "${timer} is not enabled and active."
    done
    grep -qF 'qr(^openalgo@.+\.service$)} = 0;' /etc/needrestart/conf.d/90-openalgo.conf 2>/dev/null \
        && ok "needrestart never restarts openalgo@" || bad "needrestart may restart OpenAlgo after an update."
}

check_kernel() {
    local mode="$1" file=/etc/sysctl.d/90-openalgo-hardening.conf key value have count=0
    step "Kernel settings (${file})"
    [ -f "$file" ] || { bad "${file} is missing."; return; }
    while IFS='=' read -r key value; do
        key=$(echo "$key" | tr -d ' ')
        value=$(echo "$value" | tr -d ' ')
        case "$key" in '' | \#*) continue ;; esac
        count=$((count + 1))
        have=$(sysctl -n "$key" 2>/dev/null || echo missing)
        [ "$have" = "$value" ] || bad "${key} is ${have}, not ${value}."
    done < "$file"
    [ "$count" -ge 20 ] && ok "${count} settings applied" || bad "Only ${count} settings in ${file}."
    grep -Eq '^[[:space:]]*net\.ipv4\.(ip_forward|conf\.[a-z]+\.forwarding)' "$file" && bad "${file} sets forwarding."
    if [ "$mode" = docker ]; then
        [ "$(sysctl -n net.ipv4.ip_forward)" = 1 ] && ok "forwarding still on for Docker" || bad "Forwarding is off: Docker's networks need it."
    fi
}

check_logs_and_ssh() {
    step "The journal's cap, SSH and the firewall"
    grep -Eq '^SystemMaxUse=' <<< "$(systemd-analyze cat-config systemd/journald.conf 2>/dev/null)" \
        && ok "the journal has a size cap" || bad "The journal has no SystemMaxUse."
    if compgen -G '/etc/ssh/sshd_config.d/*openalgo*' >/dev/null; then
        bad "An unattended install changed SSH: $(ls /etc/ssh/sshd_config.d/*openalgo*)."
    else
        ok "SSH settings untouched"
    fi
    ufw status | tee /tmp/ufw.txt
    grep -q '^Status: active' /tmp/ufw.txt || bad "ufw is not active."
    grep -Eq '^(OpenSSH|22/tcp) +ALLOW' /tmp/ufw.txt || bad "ufw does not let SSH in."
}

# 60 requests at once from one address, as TradingView sends its alerts at a
# candle's close: every one reaches the app. The app refuses these made-up
# addresses itself, some with its own 429 (failed webhooks are counted), so
# an answer is nginx's by the footer of nginx's error pages, not by its code.
check_burst() {
    local domain="$1" path="$2" method="$3" dir n refused answered
    dir=$(mktemp -d)
    for n in $(seq 1 60); do
        curl -sk -m 30 -X "$method" -o "${dir}/${n}.body" -w '%{http_code}\n' \
            "https://${domain}${path}" > "${dir}/${n}.code" 2>/dev/null &
    done
    wait
    # A connection that failed is written as 000 by curl.
    answered=$(cat "${dir}"/*.code | grep -Evc '^000$' || true)
    refused=$( (grep -l '<center>nginx' "${dir}"/*.body 2>/dev/null || true) | wc -l | tr -d ' ')
    rm -rf "$dir"
    if [ "$answered" = 60 ] && [ "$refused" = 0 ]; then
        ok "60 ${method} ${path} at once all reached the app"
    else
        bad "60 ${method} ${path} at once: ${answered} answered, ${refused} of them by nginx, not the app."
    fi
}

check_bursts() {
    local domain="$1"
    step "nginx passes a burst on to the app"
    check_burst "$domain" /strategy/webhook/ci-not-a-webhook POST
    check_burst "$domain" /chartink/webhook/ci-not-a-webhook POST
    check_burst "$domain" /flow/webhook/ci-not-a-webhook POST
    check_burst "$domain" /favicon.ico GET
}

check_nginx() {
    local domain="$1" code limited=0 cross=0 h
    step "nginx: server_tokens, HTTP/2, the request limits"
    nginx -T 2>/dev/null > /tmp/nginx-T.txt
    # shellcheck disable=SC2016 # nginx's variables, matched as text
    grep -q 'limit_req_zone $openalgo_signin_key zone=openalgo_signin:10m rate=10r/m;' /tmp/nginx-T.txt \
        || bad "The sign-in limit zone is missing."
    grep -q 'limit_req zone=openalgo_signin burst=10 nodelay;' /tmp/nginx-T.txt || bad "The site does not use the sign-in limit."
    # shellcheck disable=SC2016 # nginx's variables, matched as text
    grep -q 'limit_req_zone $binary_remote_addr zone=openalgo_api:10m rate=100r/s;' /tmp/nginx-T.txt \
        || bad "The API zone is not 100 a second (the app's own /api/v1 limit)."
    # shellcheck disable=SC2016 # nginx's variables, matched as text
    grep -q 'limit_req_zone $binary_remote_addr zone=openalgo_general:10m rate=100r/s;' /tmp/nginx-T.txt \
        || bad "The zone of pages and webhooks is not 100 a second."
    grep -q 'limit_req zone=openalgo_general burst=200 nodelay;' /tmp/nginx-T.txt \
        || bad "The site does not take a burst of 200 page and webhook requests."
    [ "$(grep -c 'limit_conn openalgo_feed 40;' /tmp/nginx-T.txt)" -ge 2 ] \
        || bad "The feed (/ws and /ws/) has no connection limit per address."
    [ "$(grep -Ec '^[[:space:]]*server_tokens off;' /tmp/nginx-T.txt)" -ge 4 ] || bad "server_tokens is not off in every OpenAlgo server block."
    h=$(curl -sk -m 10 -D - -o /dev/null "https://${domain}/" | tr -d '\r' | grep -i '^server:' || true)
    [ "$h" = "Server: nginx" ] || [ "$h" = "server: nginx" ] && ok "Server header names no version" || bad "Server header: ${h:-none}."
    code=$(curl -sk -m 10 --http2 -o /dev/null -w '%{http_version}' "https://${domain}/" || true)
    [ "$code" = 2 ] && ok "HTTP/2 offered" || bad "HTTP/2 is not offered (got HTTP/${code})."
    grep -qF 'location ~ /\.(?!well-known/) {' /tmp/nginx-T.txt || bad "Dot paths are not refused."
    code=$(curl -sk -m 10 -o /dev/null -w '%{http_code}' "https://${domain}/.env" || true)
    [ "$code" = 403 ] && ok "/.env refused" || bad "/.env answered ${code}, not 403."
    # Sign-in: 10 a minute with a burst of 10, so 20 at once meet nginx's
    # 429; requests a page on another site sends are not counted.
    for _ in $(seq 1 20); do
        code=$(curl -sk -m 10 -o /dev/null -w '%{http_code}' "https://${domain}/auth/login" || true)
        [ "$code" != 429 ] || limited=$((limited + 1))
    done
    [ "$limited" -ge 5 ] && ok "sign-in limited (${limited} of 20 refused)" || bad "Only ${limited} of 20 quick sign-in requests met the limit."
    sleep 3
    for _ in $(seq 1 15); do
        code=$(curl -sk -m 10 -o /dev/null -w '%{http_code}' -H 'Sec-Fetch-Site: cross-site' "https://${domain}/auth/login" || true)
        [ "$code" != 429 ] || cross=$((cross + 1))
    done
    [ "$cross" = 0 ] && ok "cross-site sign-in requests are not counted" || bad "${cross} cross-site sign-in requests met nginx's limit."
}

# A server as 1.0.14 left it, without Cloudflare's addresses in the jail, that
# has banned one of them: what update.sh does there lifts that ban alone.
check_unban() {
    # shellcheck disable=SC2016 # expanded by that bash
    bash -c 'set -euo pipefail
        . "$1"
        before=$(jail_sparing_cloudflare "" < "$OPENALGO_JAIL_FILE" | grep -vF "$JAIL_CLOUDFLARE")
        printf "%s\n" "$before" > "$OPENALGO_JAIL_FILE"
        systemctl reload fail2ban
        fail2ban-client set openalgo-signin banip 104.21.32.1
        fail2ban-client set openalgo-signin banip 198.51.100.7
        fail2ban-client status openalgo-signin
        signin_jail_cloudflare' check_unban "${here}/../install/lib/common.sh" > /tmp/f2b.txt || bad "Cloudflare's addresses did not come into the jail: $(cat /tmp/f2b.txt)"
    grep -Eq 'Banned IP list:.*104\.21\.32\.1' /tmp/f2b.txt || bad "The test did not ban Cloudflare's address: $(cat /tmp/f2b.txt)"
    fail2ban-client status openalgo-signin | sed -n 's/.*Banned IP list:[[:space:]]*//p' > /tmp/f2b.txt
    ! grep -qwF 104.21.32.1 /tmp/f2b.txt && grep -qwF 198.51.100.7 /tmp/f2b.txt \
        && ok "a Cloudflare address banned before is let in again, and no other" || bad "After the list of Cloudflare's addresses came, the jail bans: $(cat /tmp/f2b.txt)"
    fail2ban-client set openalgo-signin unbanip 198.51.100.7 > /dev/null || true
}

check_fail2ban() {
    local domain="$1" log line
    step "fail2ban, as a trader answering yes"
    log="/var/log/nginx/${domain}_access.log"
    curl -sk -m 10 -o /dev/null -X POST -d 'username=x&password=y' "https://${domain}/auth/login" || true
    # In a bash of its own: in a subshell left of `||` set -e is off, so a
    # step that failed inside went unseen. Without SSH's variables, as sudo
    # leaves them. ask_yes_no is the trader's yes to the questions.
    # shellcheck disable=SC2016 # expanded by that bash
    env -u SSH_CLIENT -u SSH_CONNECTION bash -c 'set -euo pipefail
        . "$1"
        ask_yes_no() { return 0; }
        setup_fail2ban' setup_fail2ban "${here}/../install/lib/common.sh" || bad "setup_fail2ban failed."
    for jail in sshd openalgo-signin; do
        fail2ban-client status "$jail" >/dev/null 2>&1 && ok "jail ${jail} running" || bad "fail2ban's ${jail} jail is not running."
    done
    fail2ban-client get openalgo-signin ignoreip > /tmp/f2b.txt
    grep -qF 173.245.48.0/20 /tmp/f2b.txt && ok "Cloudflare is never banned at the sign-in" || bad "fail2ban's sign-in jail would ban Cloudflare's proxy."
    fail2ban-client get sshd ignoreip > /tmp/f2b.txt
    ! grep -qF 173.245.48.0/20 /tmp/f2b.txt || bad "The SSH jail spares Cloudflare too."
    check_unban
    line=$(grep 'POST /auth/login ' "$log" | tail -n 1)
    [ -n "$line" ] || { bad "No sign-in line in ${log}."; return; }
    echo "$line" | sed -E 's/" [0-9]{3} /" 401 /' > /tmp/signin-401.log
    echo "$line" | sed -E 's/" [0-9]{3} /" 403 /' > /tmp/signin-403.log
    fail2ban-regex /tmp/signin-401.log /etc/fail2ban/filter.d/openalgo-signin.conf | tee /tmp/f2b.txt
    grep -Eq '^Lines: 1 lines, 0 ignored, 1 matched' /tmp/f2b.txt && ok "a wrong sign-in (401) is counted" || bad "The filter does not match a 401 sign-in line."
    fail2ban-regex /tmp/signin-403.log /etc/fail2ban/filter.d/openalgo-signin.conf > /tmp/f2b.txt
    grep -Eq '^Lines: 1 lines, 0 ignored, 0 matched' /tmp/f2b.txt && ok "a refused cross-site sign-in (403) is not counted" || bad "The filter counts a 403."
}

case "${1:-}" in
    prepare) prepare "${2:-}" ;;
    check)
        domain="${2:?give the domain}"
        mode="${3:?give native or docker}"
        check_updates
        check_kernel "$mode"
        check_logs_and_ssh
        check_firewall_first
        check_nginx "$domain"
        [ "$mode" != docker ] || check_bursts "$domain"
        [ "${4:-}" != --fail2ban ] || check_fail2ban "$domain"
        ;;
    bursts) check_bursts "${2:?give the domain}" ;;
    *) echo "Use: check-host.sh prepare [--ufw-ssh-only] | check <domain> <native|docker> [--fail2ban] | bursts <domain>" >&2; exit 2 ;;
esac
exit "$fail"
