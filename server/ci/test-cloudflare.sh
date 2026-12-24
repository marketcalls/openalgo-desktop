#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): `openalgo-ctl cloudflare on|off` on a
# stubbed host (stub-host.sh, with the library's own nginx functions): off
# until asked for, refused and warned of while the domain does not go
# through Cloudflare's proxy, only Cloudflare's networks are ever written,
# and a list that is not Cloudflare's changes nothing. What a real nginx makes of the
# file is check-cloudflare.sh's, on a real host.
#
#   server/ci/test-cloudflare.sh

# The stubs are called by the script under test, which also expands CASE.
# shellcheck disable=SC2329,SC2016
set -euo pipefail
# shellcheck source-path=SCRIPTDIR source=stub-host.sh
. "$(dirname "${BASH_SOURCE[0]}")/stub-host.sh"
export REAL_SITES=1
# Cloudflare's answer, ${T}/list, and an update.sh that installs nothing.
export CASE='curl() { cat "${T}/list" 2>/dev/null || return 6; }
    installed_version() { echo 1.0.14; }; download_deb() { echo "/x/$1"; }; dpkg-deb() { echo 1.0.15; }
    install_deb() { :; }; as_service() { :; }; latest_version() { echo 1.0.15; }; docker_data_path() { :; }
    eval "${THEN:-}"'
known=$(sed -n 's/^OPENALGO_CLOUDFLARE_RANGES="\(.*\)"$/\1/p' "${install_dir}/lib/common.sh")
file="${tmp}/etc/proxy/main.cloudflare" site="${tmp}/sites/openalgo-main"

# Cloudflare's list as its API gives it, of <networks>.
list() {
    python3 -c 'import json, sys
print(json.dumps({"result": {"ipv4_cidrs": [n for n in sys.argv[1:] if "." in n], "ipv6_cidrs": [n for n in sys.argv[1:] if ":" in n]}, "success": True}))' "$@" > "${tmp}/list"
}
# One instance, main, whose site is this version's, or with "before" the one
# an earlier version wrote.
host() {
    existing
    mkdir -p "${tmp}/etc/proxy" "${tmp}/nginx"
    sed "s/@DOMAIN@/algo.example.com/; s/@INSTANCE@/main/; s#/etc/openalgo#${tmp}/etc#" "${install_dir}/../nginx/openalgo.conf.template" > "$site"
    [ "${1:-}" != before ] || sed -i '/cloudflar/d' "$site"
    ln -s "$site" "${tmp}/enabled/openalgo-main"
    # shellcheck disable=SC2086 # one argument per network
    list $known
}
trusted() { sed -n 's/^set_real_ip_from \(.*\);$/\1/p' "$file" | tr '\n' ' '; }
included() { grep -cxF "    include ${tmp}/etc/proxy/main.cloudflar[e];" "$site"; }
# The domain goes through the proxy (stub-host.sh, PROXIED) where "on" works.
on() { PROXIED=algo.example.com run openalgo-ctl cloudflare on; }
sorted() { tr ' ' '\n' | grep . | sort; }

host
if [ "$(included)" -eq 1 ] && [ ! -e "$file" ] && on && [ "$(trusted)" = "$known " ] \
    && grep -qx "real_ip_header CF-Connecting-IP;" "$file" && called "reload nginx" && [ "$(included)" -eq 1 ]; then
    ok "off until asked for; on trusts Cloudflare's networks and no other"
else
    bad "cloudflare on wrote: $(cat "$file" 2>/dev/null)"
fi
if run openalgo-ctl status && said "Cloudflare:   on" && run openalgo-ctl cloudflare off && [ -z "$(ls "${tmp}/etc/proxy")" ] && called "reload nginx" \
    && run openalgo-ctl status && ! said "Cloudflare:" && run openalgo-ctl cloudflare off main && said "Cloudflare is not on"; then
    ok "off again leaves nothing behind"
else
    bad "cloudflare off left: $(ls "${tmp}/etc/proxy")"
fi

# Without the proxy, whoever sends from Cloudflare's addresses names any
# visitor: on is refused, and where it is on already that is said.
off_command="sudo openalgo-ctl cloudflare off main"
host
if ! run openalgo-ctl cloudflare on && said "DNS only" && said "set the record to Proxied" && ! said "$off_command" \
    && [ ! -e "$file" ] && ! called "reload nginx"; then
    ok "on is refused while the domain is DNS only"
else
    bad "cloudflare on went ahead although the domain is DNS only."
fi
for unseen in "no DNS answer" "its name in the hosts file"; do
    host
    export NO_DNS=1
    if [ "$unseen" != "no DNS answer" ]; then
        NO_DNS="" && echo "127.0.1.1 Algo.Example.com algo # the hostname" > "${tmp}/hosts"
    fi
    if ! run openalgo-ctl cloudflare on && said "Nothing was changed" && [ ! -e "$file" ] \
        && THEN='ask_yes_no() { :; }' run openalgo-ctl cloudflare on && [ -e "$file" ] \
        && run openalgo-ctl status && said "cannot see whether" && said "$off_command"; then
        ok "${unseen}: the trader is asked about the proxy"
    else
        bad "cloudflare on, with ${unseen}."
    fi
    unset NO_DNS
done
for how in "openalgo-ctl status" "update.sh --force"; do
    host
    on || bad "cloudflare on failed."
    # shellcheck disable=SC2086 # the command's words
    if PROXIED=algo.example.com run $how && ! said "$off_command" \
        && run $how && said "NOT SAFE" && said "$off_command" && [ "$(trusted)" = "$known " ]; then
        ok "${how%% -*} says that on is not safe once the domain is DNS only"
    else
        bad "${how} with Cloudflare on for a domain that is DNS only."
    fi
done
if ! run openalgo-ctl cloudflare on && said "$off_command" && [ "$(trusted)" = "$known " ]; then
    ok "on again is refused too, and says how to turn it off"
else
    bad "cloudflare on again, for a domain that is DNS only."
fi

# A site an earlier version wrote gets the place for it, with update.sh or
# with the command, once.
host before
if on && [ "$(included)" -eq 1 ] && [ "$(trusted)" = "$known " ]; then
    ok "an earlier version's site is brought up to it by the command"
else
    bad "The site of an earlier version does not read ${file}."
fi
host before
if run update.sh --force && [ "$(included)" -eq 1 ] && run update.sh --force && [ "$(included)" -eq 1 ] && [ ! -e "$file" ]; then
    ok "update.sh gives an earlier version's site the place for it, and turns nothing on"
else
    bad "After update.sh the site has $(included) places for Cloudflare's addresses."
fi
host
sed -i '/cloudflar/d; /limit_conn_status/d' "$site"
cp "$site" "${tmp}/before"
if ! on && said "changed by hand" && cmp -s "$site" "${tmp}/before" && [ ! -e "$file" ]; then
    ok "a site changed by hand is left alone, and the line to add is said"
else
    bad "A site without the place for it: cloudflare on did not stop."
fi

# A change of Cloudflare's list, on again or with update.sh.
changed="${known#* } 198.41.0.0/17"
for how in "openalgo-ctl cloudflare on" "update.sh --force"; do
    host
    on || bad "cloudflare on failed."
    # shellcheck disable=SC2086 # one argument per network
    list $changed
    # shellcheck disable=SC2086 # the command's words
    if PROXIED=algo.example.com run $how && [ "$(trusted | sorted)" = "$(sorted <<< "$changed")" ] && [ "$(ls "${tmp}/etc/proxy")" = main.cloudflare ]; then
        ok "${how%% -*} brings Cloudflare's networks up to date"
    else
        bad "After ${how} nginx trusts: $(trusted)"
    fi
done

# What is not Cloudflare's list: OpenAlgo's copy the first time, else the
# list in place stays; an update goes on.
while IFS='|' read -r what make; do
    host
    eval "$make"
    if on && [ "$(trusted)" = "$known " ] && said "OpenAlgo's copy" \
        && echo "set_real_ip_from 173.245.48.0/20;" > "$file" && on && [ "$(trusted)" = "173.245.48.0/20 " ] && said "stays" \
        && run update.sh --force && [ "$(trusted)" = "173.245.48.0/20 " ] && said "every native instance is up"; then
        ok "${what}: not taken as Cloudflare's list"
    else
        bad "With ${what} for a list nginx trusts: $(trusted)"
    fi
done <<'LISTS'
no answer|rm "${tmp}/list"
a web page|echo "<html>Sign in to this network</html>" > "${tmp}/list"
an answer cut short|truncate -s 200 "${tmp}/list"
no IPv6 networks|list ${known%% 2400*}
every address|list $known 0.0.0.0/0
half of all addresses|list $known 128.0.0.0/1
a private network|list $known 192.168.0.0/16
a network with a private one in it|list $known 192.160.0.0/12
this server itself|list $known 127.0.0.1/32
a wide IPv6 network|list $known 2000::/3
an address that is not a network|list $known 173.245.48.1/20
nginx settings in it|list $known "1.1.1.0/24; } server { listen 81"
somebody else's networks|list 8.8.8.0/24 1.1.1.0/24 2001:4860::/32
LISTS

# nginx refuses the new file: the one in place goes back; the same for off.
host
on || bad "cloudflare on failed."
# shellcheck disable=SC2086 # one argument per network
list $changed
if ! THEN='nginx() { [ "$1" != -t ] || ! grep -q "198.41.0.0/17" "${T}/etc/proxy/main.cloudflare"; }' on && [ "$(trusted)" = "$known " ] \
    && ! THEN='nginx() { [ "$1" != -t ]; }' run openalgo-ctl cloudflare off && [ "$(trusted)" = "$known " ] && said "nothing was changed" && ! said /dev/null; then
    ok "nginx refuses: Cloudflare's networks stay as they were"
else
    bad "After nginx refused, it trusts: $(trusted)"
fi

# Off while visitors still come through Cloudflare is asked first.
host
on || bad "cloudflare on failed."
if ! PROXIED=algo.example.com run openalgo-ctl cloudflare off && said "Nothing was changed" && [ -e "$file" ]; then
    ok "off is refused without an answer while the domain goes through Cloudflare"
else
    bad "cloudflare off went ahead although the domain goes through Cloudflare."
fi

# A new domain keeps it; and whoever needs it is told.
if run change-domain.sh main --domain new.example.com --yes --force && [ "$(trusted)" = "$known " ] \
    && grep -qF "main.cloudflar[e];" "$site" && said "NOT SAFE" && said "$off_command"; then
    ok "a new domain keeps it, and it is said when that one is DNS only"
else
    bad "After change-domain.sh Cloudflare is off."
fi
host
told="sudo openalgo-ctl cloudflare on main"
if PROXIED=new.example.com run change-domain.sh main --domain new.example.com --yes --force && said "$told"; then
    ok "a domain behind Cloudflare is told how to turn it on"
else
    bad "A move to a domain behind Cloudflare says nothing of it."
fi
# fail2ban's sign-in jail, from an earlier version or with an older list, by
# hand made longer: Cloudflare's networks as they are now, and nothing else
# in the file changed. The library's own put_host_file writes it.
export CASE="${CASE}"'
    OPENALGO_JAIL_FILE="${T}/jail"
    fail2ban-client() {
        case "$*" in
            "status openalgo-signin") printf "Status for the jail: openalgo-signin\n|- Filter\n|  \`- Total failed:     12\n\`- Actions\n   |- Currently banned: 4\n   \`- Banned IP list:   %s\n" "${BANNED:-}" ;;
            "set openalgo-signin unbanip "*) call "unban $2 $4" ;;
        esac
    }
    eval "$(sed -n "/^put_host_file() {/,/^}/p" "$(cat "${T}/library")")"'
jail="${tmp}/jail" mark="# Cloudflare's proxy, never banned here (update.sh keeps it current):"
jail_file() {
    printf '# a note\n[sshd]\nenabled = true\nmaxretry = 4\nignoreip = 127.0.0.1/8 ::1 203.0.113.5\n\n[openalgo-signin]\nenabled = true\nbantime = 2h\n%signoreip = %s\nfindtime = 10m\n' "$1" "$2"
}
own="127.0.0.1/8 ::1 203.0.113.5"
# The domain goes through the proxy here: "on" is refused where it does not.
through_proxy() { PROXIED=algo.example.com run "$@"; }
for how in "openalgo-ctl cloudflare on" "update.sh --force"; do
    host
    jail_file "" "$own" > "$jail"
    : > "${tmp}/running/fail2ban"
    # shellcheck disable=SC2086 # the command's words
    if through_proxy $how && jail_file "${mark} ${known}
" "${own} ${known}" | cmp -s - "$jail" && called "reload fail2ban" \
        && through_proxy $how && ! called "reload fail2ban"; then
        ok "${how%% -*}: the sign-in jail spares Cloudflare, and is reloaded once"
    else
        bad "After ${how} the jail is: $(cat "$jail")"
    fi
    # shellcheck disable=SC2086 # one argument per network
    list $changed
    # shellcheck disable=SC2086 # the command's words
    if through_proxy $how && [ "$(sed -n '/openalgo-signin/,$s/^ignoreip = //p' "$jail" | sorted)" = "$(sorted <<< "${own} ${changed}")" ] && called "reload fail2ban"; then
        ok "${how%% -*}: a network Cloudflare gave up can be banned again"
    else
        bad "After a new list and ${how} the jail is: $(cat "$jail")"
    fi
    cp "$jail" "${tmp}/before"
    rm "${tmp}/list"
    # shellcheck disable=SC2086 # the command's words
    if through_proxy $how && cmp -s "$jail" "${tmp}/before" && ! called "reload fail2ban"; then
        ok "${how%% -*}: no answer from Cloudflare leaves the list in the jail"
    else
        bad "Without an answer from Cloudflare, after ${how} the jail is: $(cat "$jail")"
    fi
done
# The jail knows a newer list than the one OpenAlgo ships, and this instance
# has none yet: without an answer the shipped one must not take its place.
host
# shellcheck disable=SC2086 # one argument per network
list $changed
jail_file "" "$own" > "$jail"
run update.sh --force || bad "update.sh failed."
cp "$jail" "${tmp}/before"
rm "${tmp}/list"
if [ ! -e "$file" ] && on && [ "$(trusted)" = "$known " ] && cmp -s "$jail" "${tmp}/before" && grep -q "198.41.0.0/17" "$jail"; then
    ok "cloudflare on for the first time, without an answer: a newer list in the jail stays"
else
    bad "The first cloudflare on without an answer left the jail as: $(cat "$jail")"
fi
# fail2ban keeps a ban when the address becomes one it ignores: the visitors
# behind that Cloudflare address would stay locked out for the rest of it.
host
jail_file "" "$own" > "$jail"
: > "${tmp}/running/fail2ban"
if BANNED="198.51.100.7 104.21.32.1 2606:4700::6810:1 2001:db8::9" run update.sh --force \
    && [ "$(grep '^unban ' "${tmp}/calls" | tr '\n' ';')" = "unban openalgo-signin 104.21.32.1;unban openalgo-signin 2606:4700::6810:1;" ] \
    && [ "$(grep -n '^reload fail2ban' "${tmp}/calls" | cut -d: -f1)" -lt "$(grep -n '^unban ' "${tmp}/calls" | sed -n '1s/:.*//p')" ] \
    && said "104.21.32.1" && ! said "198.51.100.7"; then
    ok "a Cloudflare address banned before is let in again, and no other"
else
    bad "With Cloudflare's addresses banned, update.sh did not lift just those."
fi
host
rm "${tmp}/list"
jail_file "" "$own" > "$jail"
if run update.sh --force && jail_file "${mark} ${known}
" "${own} ${known}" | cmp -s - "$jail" && ! called "reload fail2ban"; then
    ok "no answer the first time: OpenAlgo's copy; a fail2ban that is off stays off"
else
    bad "Without an answer from Cloudflare the first time the jail is: $(cat "$jail")"
fi
host
printf '[sshd]\nignoreip = 127.0.0.1/8\n' > "$jail"
: > "${tmp}/running/fail2ban"
if run update.sh --force && [ "$(cat "$jail")" = "$(printf '[sshd]\nignoreip = 127.0.0.1/8')" ] && ! called "reload fail2ban" \
    && rm "$jail" && run update.sh --force && [ ! -e "$jail" ]; then
    ok "a server without the sign-in jail stays without it"
else
    bad "update.sh changed the SSH jail: $(cat "$jail")"
fi

# The user guide's file for every site, from before this command.
host
mkdir -p "${tmp}/nginx/conf.d"
echo "real_ip_header CF-Connecting-IP;" > "${tmp}/nginx/conf.d/cloudflare-real-ip.conf"
if PROXIED=new.example.com run change-domain.sh main --domain new.example.com --yes --force && ! said "$told"; then
    ok "not where nginx reads it from Cloudflare already"
else
    bad "A server that reads the visitor from Cloudflare is told to turn it on."
fi

exit "$fail"
