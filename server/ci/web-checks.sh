#!/usr/bin/env bash
# CI (server.yml, server-web-scan and the native install smoke): the server
# as the internet sees it, through the installed nginx site and directly at
# the app (docs/server-build.md, W5, W9, W12 and the checklist).
#
#   server/ci/web-checks.sh <domain> <app http port>
#
# <domain> must resolve to this machine (CI adds it to /etc/hosts) and the
# site must use the installer's self-signed certificate (--no-tls).
#
# Checks marked PENDING depend on lane114/proxy (W5: the app's own HSTS and
# Permissions-Policy, the Secure cookie, the Host allowlist without IP
# literals, the loopback-free CSP). With PROXY_LANE_MERGED=true they fail
# the job; otherwise they print a warning. The integration lane sets it.

# `ok` only prints, so `test && ok || bad` cannot run both.
# shellcheck disable=SC2015
set -euo pipefail
domain="${1:?give the domain}"
app_port="${2:?give the HTTP port of the app}"
proxy_merged="${PROXY_LANE_MERGED:-false}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail=0
bad() { echo "::error::$1"; fail=1; }
pending() {
    if [ "$proxy_merged" = true ]; then
        bad "$1"
    else
        echo "::warning::PENDING lane114/proxy: $1"
    fi
}
ok() { echo "ok: $1"; }
site="https://${domain}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Status of a request; headers to $tmp/h, body to $tmp/b.
req() {
    curl -sk -m 30 -D "$tmp/h" -o "$tmp/b" -w '%{http_code}' "$@" || true
}
header_count() { grep -ci "^${1}:" "$tmp/h" || true; }
header_value() { grep -i "^${1}:" "$tmp/h" | head -n 1 | cut -d: -f2- | tr -d '\r' | sed 's/^ *//'; }

# Every security header once, on a page, an API answer and an error. nginx
# sends them; via=app says whether the app's own copy is expected directly.
check_headers() {
    local what="$1" via="$2" name
    for name in X-Frame-Options X-Content-Type-Options Referrer-Policy Content-Security-Policy; do
        case "$(header_count "$name")" in
            1) ;;
            0) bad "${what} (${via}): no ${name}." ;;
            *) bad "${what} (${via}): ${name} more than once." ;;
        esac
    done
    [ "$(header_value X-Frame-Options)" = DENY ] || bad "${what} (${via}): X-Frame-Options is not DENY."
    [ "$(header_value X-Content-Type-Options)" = nosniff ] || bad "${what} (${via}): no nosniff."
    header_value Content-Security-Policy | grep -q "frame-ancestors 'none'" \
        || bad "${what} (${via}): the CSP lacks frame-ancestors 'none'."
    if header_value Content-Security-Policy | grep -Eq '127\.0\.0\.1|localhost'; then
        pending "${what} (${via}): the CSP names loopback, which on a visitor's browser is the visitor's own computer."
    fi
    for name in Strict-Transport-Security Permissions-Policy; do
        case "$(header_count "$name")" in
            1) ;;
            0) if [ "$via" = nginx ]; then bad "${what} (nginx): no ${name}."; else pending "${what} (app): no ${name} from the app itself."; fi ;;
            *) bad "${what} (${via}): ${name} more than once." ;;
        esac
    done
}

echo "== Through nginx: ${site}"
code=$(req "${site}/")
[ "$code" = 200 ] && ok "the page answers" || bad "The page answered ${code}, not 200."
check_headers "the page" nginx
nginx_policy=$(header_value Permissions-Policy)
code=$(req -X POST -H 'Content-Type: application/json' -d '{}' "${site}/api/v1/ping")
[ "$code" = 503 ] && ok "/api/v1/ping is locked (503)" || bad "/api/v1/ping answered ${code}, not the locked 503."
grep -q '"status": *"error"' "$tmp/b" || bad "The locked answer is not the web's error envelope: $(head -c 300 "$tmp/b")"
check_headers "an API answer" nginx
code=$(req -X POST -H 'Content-Type: application/json' -d '{}' "${site}/api/v1/no-such-endpoint")
case "$code" in 4??|5??) ok "an unknown endpoint answers ${code}" ;; *) bad "An unknown endpoint answered ${code}." ;; esac
check_headers "an error" nginx
for name in Content-Security-Policy Cross-Origin-Opener-Policy; do
    [ "$(header_count "$name")" = 1 ] || bad "An app answer through nginx carries ${name} $(header_count "$name") times, not once."
done

echo "== An answer nginx makes itself carries a closed CSP and COOP"
# A body over client_max_body_size (101m) is refused by nginx (413) from
# its Content-Length, before the app sees it.
code=$(req -X POST -H 'Content-Type: application/json' -H 'Content-Length: 209715200' --data-binary '' "${site}/api/v1/ping")
[ "$code" = 413 ] && ok "nginx refuses an oversized body (413)" || bad "An oversized body answered ${code}, not nginx's 413."
check_headers "nginx's own 413" nginx
header_value Content-Security-Policy | grep -q "default-src 'none'" \
    || bad "nginx's own 413 has no closed CSP: $(header_value Content-Security-Policy)"
[ "$(header_value Cross-Origin-Opener-Policy)" = same-origin ] \
    || bad "nginx's own 413 has no Cross-Origin-Opener-Policy same-origin."

echo "== The session cookie"
req "${site}/auth/csrf-token" >/dev/null
cookie=$(grep -i '^set-cookie: *session=' "$tmp/h" | head -n 1 | tr -d '\r' || true)
if [ -z "$cookie" ]; then
    echo "::warning::PENDING W6: no session cookie is issued before a sign-in; the cookie's flags are checked once CI can sign in (setup from the command line)."
else
    echo "$cookie" | grep -qi 'httponly' || bad "The session cookie is not HttpOnly."
    echo "$cookie" | grep -qi 'samesite=lax' || bad "The session cookie is not SameSite=Lax."
    echo "$cookie" | grep -qi '; *secure' || pending "The session cookie is not Secure on https://${domain}."
fi

echo "== Names and addresses other than the domain get no answer from nginx"
# nginx's 444 closes the connection without an answer: curl reports an
# empty reply (52) or, over TLS, an end without close_notify (56); over
# HTTP/2, which the sites turn on for all of port 443, a stream closed
# before any header (92). A refused connection (7) means nginx is not
# listening at all.
no_answer() {
    local what="$1" rc=0
    shift
    curl -sk -m 10 -o /dev/null "$@" || rc=$?
    case "$rc" in
        52 | 56 | 92) ok "${what}: no answer (curl exit ${rc})" ;;
        *) bad "${what}: curl exit ${rc}, expected no answer (52, 56, or 92 over HTTP/2)." ;;
    esac
}
no_answer "http://127.0.0.1/" "http://127.0.0.1/"
no_answer "https://127.0.0.1/" "https://127.0.0.1/"
no_answer "https://127.0.0.1/ (HTTP/1.1)" --http1.1 "https://127.0.0.1/"
no_answer "http://stranger.example" --resolve "stranger.example:80:127.0.0.1" "http://stranger.example/"
no_answer "https://stranger.example" --resolve "stranger.example:443:127.0.0.1" "https://stranger.example/"
no_answer "https://stranger.example (HTTP/1.1)" --http1.1 --resolve "stranger.example:443:127.0.0.1" "https://stranger.example/"

echo "== Directly at the app (127.0.0.1:${app_port})"
app="http://127.0.0.1:${app_port}"
code=$(req -H "Host: ${domain}" "${app}/")
[ "$code" = 200 ] || bad "The app answered ${code} for its own domain."
check_headers "the page" app
app_policy=$(header_value Permissions-Policy)
[ "$app_policy" = "$nginx_policy" ] && ok "nginx sends the app's Permissions-Policy" \
    || bad "nginx's Permissions-Policy (${nginx_policy}) is not the app's (${app_policy}): update server/nginx/openalgo.conf.template."
code=$(req -H "Host: stranger.example" "${app}/")
case "$code" in 2??|3??) bad "The app served Host stranger.example (${code})." ;; *) ok "Host stranger.example refused (${code})" ;; esac
code=$(req -H "Host: 203.0.113.7" "${app}/")
case "$code" in 2??|3??) pending "The app served an IP address as Host (${code})." ;; *) ok "Host 203.0.113.7 refused (${code})" ;; esac

echo "== Every non-public route refuses an anonymous request"
python3 -I "${here}/anonymous_routes.py" --base "$app" --host "$domain" \
    --routes "${here}/../../src-tauri/src/server/routes" || fail=1

echo "== The feed checks Origin, through nginx"
ws() {
    curl -sk -m 5 --http1.1 -o /dev/null -w '%{http_code}' -H 'Connection: Upgrade' -H 'Upgrade: websocket' \
        -H 'Sec-WebSocket-Version: 13' -H "Sec-WebSocket-Key: $(head -c 16 /dev/urandom | base64)" "$@" "${site}/ws" || true
}
code=$(ws -H "Origin: https://stranger.example")
[ "$code" != 101 ] && ok "a foreign Origin is refused (${code})" || bad "The feed accepted a foreign Origin."
code=$(ws -H "Origin: ${site}")
[ "$code" = 101 ] && ok "the site's own Origin is accepted" || bad "The feed refused the site's own Origin (${code})."
code=$(ws)
[ "$code" = 101 ] && ok "a program without Origin is accepted" || bad "The feed refused a program without Origin (${code})."

exit "$fail"
