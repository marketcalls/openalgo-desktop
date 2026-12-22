#!/usr/bin/env bash
# CI (server.yml, server-install-smoke, Ubuntu rows): the account of a
# fresh install over HTTPS, as a trader's browser makes it
# (docs/server-build.md, W6). Two-factor sign-in is off by default.
#
#   server/ci/account-checks.sh <domain> <password> [<setup link>|--exists]
#
# Without a setup link (the default install, as on OpenAlgo web): the
# site says it asks for none, its setup form alone creates the account, and
# a second form is refused. With a setup link (--setup-link): the site says
# it asks for one, /setup is refused without its token and with a wrong
# one, creates the account once with it, and is closed afterwards. With
# --exists (the installer made the account from --admin-user): the setup
# form is closed from the start. Then, for every kind of install: the
# password alone signs in and opens the keys; the session cookie is
# HttpOnly, SameSite=Lax and Secure; Profile shows a new authenticator only
# after the password, never cached.

# `ok` only prints, so `test && ok || bad` cannot run both.
# shellcheck disable=SC2015
set -euo pipefail
domain="${1:?give the domain}"
password="${2:?give the password}"
link="${3:-}"
site="https://${domain}"
fail=0
bad() { echo "::error::$1"; fail=1; }
ok() { echo "ok: $1"; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
jar="${tmp}/cookies"

# A request as the site's own page sends it: status; headers to $tmp/h,
# body to $tmp/b.
req() {
    curl -sk -m 30 -b "$jar" -c "$jar" -D "$tmp/h" -o "$tmp/b" -w '%{http_code}' \
        -H "Origin: ${site}" "$@" || true
}
csrf() {
    req "${site}/auth/csrf-token" >/dev/null
    sed -n 's/.*"csrf_token": *"\([^"]*\)".*/\1/p' "$tmp/b"
}
post() {
    local path="$1" body="$2"
    req -X POST -H 'Content-Type: application/json' -H "X-CSRFToken: $(csrf)" --data-binary "$body" "${site}${path}"
}
field() { sed -n "s/.*\"$1\": *\"\\([^\"]*\\)\".*/\\1/p" "$tmp/b"; }
# The sign-in page's limit is 5 checks a minute per address: a new minute.
next_minute() { sleep 61; }

account='"username":"trader","email":"trader@example.com","password":"'"${password}"'","confirm_password":"'"${password}"'"'
other='"username":"intruder","email":"intruder@example.com","password":"'"${password}"'","confirm_password":"'"${password}"'"'
# Whether the site says it asks for its setup link: true or false.
asks_link() {
    req "${site}/auth/check-setup" >/dev/null
    sed -n 's/.*"needs_setup_link": *\([a-z]*\).*/\1/p' "$tmp/b"
}
if [ "$link" = --exists ]; then
    echo "== The account the installer made"
    [ "$(asks_link)" = false ] && ok "the site asks for no setup link" || bad "The site asks for a setup link: $(head -c 300 "$tmp/b")"
    code=$(post /setup "{${other}}")
    [ "$code" = 400 ] && grep -q 'already exists' "$tmp/b" && ok "the setup form is refused; setup is closed" \
        || bad "/setup beside the installer's account answered ${code}: $(head -c 300 "$tmp/b")"
elif [ -n "$link" ]; then
    echo "== The account from the setup link"
    token="${link#*#}"
    [ "$(asks_link)" = true ] && ok "the site asks for its setup link" || bad "The site does not say it asks for its link: $(head -c 300 "$tmp/b")"
    code=$(post /setup "{${account}}")
    [ "$code" = 403 ] && ok "/setup without the link's token is refused" || bad "/setup without a token answered ${code}."
    code=$(post /setup "{${account},\"setup_token\":\"${token%?}x\"}")
    [ "$code" = 403 ] && ok "a wrong token is refused" || bad "/setup with a wrong token answered ${code}."
    code=$(post /setup "{${account},\"setup_token\":\"${token}\"}")
    [ "$code" = 200 ] && ok "the link created the account" || bad "/setup with the link answered ${code}: $(head -c 300 "$tmp/b")"
    code=$(post /setup "{${other},\"setup_token\":\"${token}\"}")
    [ "$code" = 400 ] && ok "the link works once; setup is closed" || bad "/setup with the used link answered ${code}."
else
    echo "== The account from the setup form, as on OpenAlgo web"
    [ "$(asks_link)" = false ] && ok "the site asks for no setup link" || bad "The site asks for a setup link: $(head -c 300 "$tmp/b")"
    code=$(post /setup "{${account}}")
    [ "$code" = 200 ] && ok "the form created the account" || bad "/setup answered ${code}: $(head -c 300 "$tmp/b")"
    code=$(post /setup "{${other}}")
    [ "$code" = 400 ] && grep -q 'already exists' "$tmp/b" && ok "a second form is refused; setup is closed" \
        || bad "A second /setup answered ${code}: $(head -c 300 "$tmp/b")"
fi
next_minute

echo "== The password alone signs in"
rm -f "$jar"
code=$(post /auth/login "{\"username\":\"trader\",\"password\":\"${password}\"}")
[ "$code" = 200 ] && [ "$(field status)" = success ] && ok "signed in with the password" \
    || bad "The sign-in answered ${code}: $(head -c 300 "$tmp/b")"
cookie=$(grep -i '^set-cookie: *session=' "$tmp/h" | head -n 1 | tr -d '\r' || true)
echo "$cookie" | grep -qi 'httponly' || bad "The session cookie is not HttpOnly: ${cookie}"
echo "$cookie" | grep -qi 'samesite=lax' || bad "The session cookie is not SameSite=Lax: ${cookie}"
echo "$cookie" | grep -qi '; *secure' || bad "The session cookie is not Secure: ${cookie}"
code=$(req -X POST -H 'Content-Type: application/json' -d '{"apikey":"not-a-real-key"}' "${site}/api/v1/ping")
[ "$code" != 503 ] && ok "the API is open after the sign-in (${code})" || bad "The API stayed locked after the sign-in."

echo "== Profile shows a new authenticator only after the password"
code=$(post /auth/2fa/enroll '{}')
[ "$code" = 400 ] && ! grep -q totp_secret "$tmp/b" && ok "no key without the password" \
    || bad "Two-factor setup without the password answered ${code}: $(head -c 300 "$tmp/b")"
code=$(post /auth/2fa/enroll '{"password":"Not-The-Password-1!"}')
[ "$code" = 400 ] && ! grep -q totp_secret "$tmp/b" && ok "no key with a wrong password" \
    || bad "Two-factor setup with a wrong password answered ${code}."
next_minute
code=$(post /auth/2fa/enroll "{\"password\":\"${password}\"}")
[ "$code" = 200 ] && [ -n "$(field totp_secret)" ] && ok "a key after the password" \
    || bad "Two-factor setup with the password answered ${code}."
grep -i '^cache-control:' "$tmp/h" | grep -qi 'no-store' || bad "The key's answer may be cached (no Cache-Control: no-store)."
first=$(field totp_secret)
post /auth/2fa/enroll "{\"password\":\"${password}\"}" >/dev/null
[ "$(field totp_secret)" != "$first" ] && ok "a new key each time" || bad "The same key was shown twice."
code=$(req "${site}/auth/2fa/status")
grep -q '"totp_required_for_login": *false' "$tmp/b" && ok "two-factor sign-in stays off until a code proves the key" \
    || bad "Two-factor sign-in changed without a code: $(head -c 300 "$tmp/b")"
code=$(req "${site}/auth/profile-data")
grep -q "$first" "$tmp/b" && bad "Profile's data carries the authenticator key."

exit "$fail"
