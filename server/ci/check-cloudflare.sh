#!/usr/bin/env bash
# CI (server.yml, server-install-smoke, from smoke-native.sh): whom nginx and
# the app take for the visitor with `openalgo-ctl cloudflare` off, on and off
# again, on a host the installer set up. An address of Cloudflare's and one
# of nobody's (RFC 5737) are put on the loopback interface to ask from. Run
# as root, on a throwaway host only.
#
#   server/ci/check-cloudflare.sh <instance> <domain>

set -euo pipefail
instance="${1:?give the instance}" domain="${2:?give its domain}"
cloudflare=173.245.48.7 stranger=198.51.100.7 visitor=203.0.113.77
fail=0
# shellcheck disable=SC2329 # the trap calls it
cleanup() {
    ip address del "${cloudflare}/32" dev lo 2> /dev/null || true
    ip address del "${stranger}/32" dev lo 2> /dev/null || true
    names 127.0.0.1
}
# The hosts file gives <domain> as <address>: Cloudflare's for the domain of
# a proxied record, without which "on" is refused.
# shellcheck disable=SC2329 # the trap calls it too
names() {
    local kept
    kept=$(grep -v " ${domain}\$" /etc/hosts) || true
    printf '%s\n%s %s\n' "$kept" "$1" "$domain" > /etc/hosts
}
trap cleanup EXIT
ip address add "${cloudflare}/32" dev lo
ip address add "${stranger}/32" dev lo

# The visitor nginx logs for a request from <address> that names another.
seen_from() {
    curl -sk -o /dev/null --interface "$1" --resolve "${domain}:443:127.0.0.1" \
        -H "CF-Connecting-IP: ${visitor}" -H "X-Forwarded-For: ${visitor}" -H "X-Real-IP: ${visitor}" "https://${domain}/"
    sleep 0.2
    tail -n 1 "/var/log/nginx/${domain}_access.log" | cut -d' ' -f1
}
expect() {
    local what="$1" from="$2" want="$3" got
    got=$(seen_from "$from")
    if [ "$got" = "$want" ]; then
        echo "ok: ${what}: ${got}"
    else
        echo "::error::${what}: nginx took ${got} for the visitor, not ${want}."
        fail=1
    fi
}

expect "off, from Cloudflare's address" "$cloudflare" "$cloudflare"
if openalgo-ctl cloudflare on "$instance" < /dev/null; then
    echo "::error::cloudflare on went ahead although ${domain} does not go through Cloudflare's proxy."
    fail=1
fi
names "$cloudflare"
openalgo-ctl cloudflare on "$instance"
# nginx takes the new settings a moment after the reload.
sleep 2
expect "on, from Cloudflare's address" "$cloudflare" "$visitor"
expect "on, from any other address" "$stranger" "$stranger"
expect "on, from this server itself" 127.0.0.1 127.0.0.1
[ "$(stat -c '%U %a' /etc/openalgo/proxy)" = "root 700" ] \
    || { echo "::error::Others than root can put a file beside nginx's list of Cloudflare's addresses."; fail=1; }
names 127.0.0.1
openalgo-ctl cloudflare off "$instance"
sleep 2
expect "off again, from Cloudflare's address" "$cloudflare" "$cloudflare"

exit "$fail"
