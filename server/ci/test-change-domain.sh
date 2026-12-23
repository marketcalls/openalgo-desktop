#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): change-domain.sh on a stubbed host
# (stub-host.sh, with the library's own nginx site functions), stopped at
# each of its steps: the old domain works afterwards as before, and the same
# command run again finishes the move without losing the copy of the old
# site. "Works" is what a visitor needs: the site nginx last loaded, both of
# the app's addresses, the domain file and a running instance agree.
#
#   server/ci/test-change-domain.sh

# The stubs are called by the script under test, which also expands CASE.
# shellcheck disable=SC2329,SC2016
set -euo pipefail
# shellcheck source-path=SCRIPTDIR source=stub-host.sh
. "$(dirname "${BASH_SOURCE[0]}")/stub-host.sh"
export REAL_SITES=1
old=algo.example.com new=new.example.com

site_for() { sed "s/@DOMAIN@/$1/; s/@INSTANCE@/main/" "${install_dir}/../nginx/openalgo.conf.template"; }
domain_kept_in() { if [ "$instance" = main ]; then echo "${tmp}/etc/main.domain"; else echo "${tmp}/opt/${instance}/domain"; fi; }
# <instance> running on the old domain, native (main) or in Docker.
instance=main
on_old_domain() {
    existing
    if [ "$instance" != main ]; then
        rm "${tmp}"/etc/main.* "${tmp}/running/main"
        mkdir -p "${tmp}/opt/${instance}"
        printf '      - "127.0.0.1:5000:5000"\n      - "127.0.0.1:8765:8765"\n' > "${tmp}/opt/${instance}/docker-compose.yaml"
        : > "${tmp}/running/${instance}"
    fi
    echo "$old" > "$(domain_kept_in)"
    site_for "$old" > "${tmp}/sites/openalgo-${instance}"
    ln -s "${tmp}/sites/openalgo-${instance}" "${tmp}/enabled/openalgo-${instance}"
    cp -RL "${tmp}/enabled" "${tmp}/live"
    mkdir -p "${tmp}/app/${instance}"
    echo "https://${old}" > "${tmp}/app/${instance}/host_server"
    echo "wss://${old}/ws" > "${tmp}/app/${instance}/websocket_url"
}
# What does not agree with <instance> serving <domain>, or nothing.
wrong_for() {
    local domain="$1"
    grep -q "server_name ${domain};" "${tmp}/live/openalgo-${instance}" || echo "nginx serves another domain"
    cmp -s "${tmp}/sites/openalgo-${instance}" "${tmp}/live/openalgo-${instance}" || echo "nginx did not load the site's file"
    [ "$(cat "${tmp}/app/${instance}/host_server")" = "https://${domain}" ] || echo "the app has another address"
    [ "$(cat "${tmp}/app/${instance}/websocket_url")" = "wss://${domain}/ws" ] || echo "the feed has another address"
    [ "$(cat "$(domain_kept_in)")" = "$domain" ] || echo "the domain file names another"
    [ ! -f "$(domain_kept_in).moving" ] || echo "the move is marked as unfinished"
    [ -e "${tmp}/running/${instance}" ] || echo "OpenAlgo is stopped"
    [ ! -e "${tmp}/sites/openalgo-challenge-${instance}" ] || echo "the challenge's site was left"
}
move() { run change-domain.sh "$instance" --domain "${1:-$new}" --yes --force; }
kept="${tmp}/sites/openalgo-main.${old}.bak"
old_site_kept() { site_for "$old" | cmp -s - "$kept"; }

on_old_domain
if move && [ -z "$(wrong_for "$new")" ] && old_site_kept && said "OpenAlgo for ${new} is running" \
    && [ "$(grep -n -m 1 certbot "${tmp}/calls" | cut -d: -f1)" -lt "$(grep -n "^stop main" "${tmp}/calls" | cut -d: -f1)" ]; then
    ok "a move, with the certificate before anything is stopped"
else
    bad "The move went wrong: $(wrong_for "$new")"
fi
if ! move && said "main already serves ${new}." && ! called "stop main"; then
    ok "a move to the domain it is on is refused"
else
    bad "A move to the instance's own domain went on."
fi
# There and back and there again: the first copy is never written over.
echo "# the operator's own line" >> "${tmp}/sites/openalgo-main"
cp "${tmp}/sites/openalgo-main" "${tmp}/edited"
if move "$old" && move && move "$old" && [ -z "$(wrong_for "$old")" ] && old_site_kept \
    && cmp -s "${tmp}/edited" "${tmp}/sites/openalgo-main.${new}.bak" \
    && [ "$(find "${tmp}/sites" -name "openalgo-main.${new}.*.bak" | wc -l)" -eq 1 ]; then
    ok "a copy of an old site is never written over; another gets its date"
else
    bad "A second move wrote over a copy: $(ls "${tmp}/sites")"
fi

# Each step failing in turn: its name, whether the instance may have been
# stopped by then, the reason the run gives (- for a lost session, which has
# no terminal left), and the settings that make it fail.
new_live='grep -q "https://new" "${T}/app/main/host_server"'
wrap() { printf 'eval "real_$(declare -f %s)"; %s() { %s; real_%s "$@"; }' "$1" "$1" "$2" "$1"; }
stops_at() {
    local what="$1" when="$2" reason="$3" after
    shift 3
    on_old_domain
    # shellcheck disable=SC2163 # each is a NAME=value
    if (export "$@"; move); then
        bad "Although ${what}, the move said it was done."
        return 0
    fi
    after=$(wrong_for "$old")
    if [ -n "$after" ]; then
        bad "When ${what}, ${old} did not work afterwards: ${after}"
    elif [ "$when" = running ] && called "stop main"; then
        bad "When ${what}, the instance was stopped."
    elif [ "$reason" != - ] && ! { said "$reason" && grep -Eq "main (is on|serves) ${old} as before" "${tmp}/said"; }; then
        bad "When ${what}, the run did not say why and what state the server is in."
    elif ! move || [ -n "$(wrong_for "$new")" ] || ! old_site_kept; then
        bad "After ${what}, the same command again did not finish: $(wrong_for "$new")"
    else
        ok "${what}: ${old} works as before, and the same command again finishes"
    fi
}
stops_at "the certificate is refused" running "did not issue a certificate" CERTIFICATE=refused
stops_at "nginx refuses the challenge's site" running "nginx refused the new" NGINX_REFUSES=openalgo-challenge-main
stops_at "the session is lost at the certificate" running - \
    'CASE=certbot() { exec 2>&-; kill -HUP $$; sleep 1; }'
stops_at "the old site cannot be copied" running "Could not keep a copy of the old site" \
    'CASE=cp() { case "$*" in *.bak.part) echo half > "${T}/sites/openalgo-main.algo.example.com.bak.part"; return 1 ;; esac; command cp "$@"; }'
stops_at "the instance does not stop" stopped "main could not be stopped" \
    'CASE=stop_instance() { call "stop main"; return 1; }'
stops_at "the server address is refused" stopped "Could not set the server's address" \
    'SERVER_FAILS=config set host_server https://new*'
stops_at "the feed address is refused" stopped "Could not set the feed's address" \
    'SERVER_FAILS=config set websocket_url wss://new*'
stops_at "no address can be written, the old ones included" stopped "Could not set the server's address" \
    'SERVER_FAILS=config set*'
stops_at "Ctrl+C at the feed address" stopped "The move to ${new} did not finish" \
    "CASE=$(wrap run_server_command 'case "$*" in *wss://new*) kill -INT $$; sleep 1; return 1 ;; esac')"
stops_at "the new site cannot be filled in" stopped "Could not write the nginx site openalgo-main" \
    "CASE=$(wrap render 'case "$1" in *challenge*) ;; *) return 1 ;; esac')"
stops_at "the new site cannot be written" stopped "Could not write ${tmp}/sites/openalgo-main " \
    "CASE=$(wrap install 'case "$*" in *"${T}/sites/openalgo-main") echo half > "${T}/sites/openalgo-main"; return 1 ;; esac')"
stops_at "nginx refuses the new site" stopped "nginx refused the new ${tmp}/sites/openalgo-main " NGINX_REFUSES=openalgo-main
stops_at "nginx refuses everything by then" stopped "nginx refused the new" \
    "CASE=$(wrap run_server_command 'case "$*" in *wss://new*) : > "${T}/broken" ;; esac'); $(wrap start_instance 'rm "${T}/broken"')"
stops_at "nginx does not reload" stopped "nginx did not reload" \
    "CASE=$(wrap systemctl 'case "$1" in reload | restart) ! grep -q "server_name new" "${T}/enabled/openalgo-main" || return 1 ;; esac')"
stops_at "OpenAlgo does not start" stopped "openalgo@main did not start" \
    "CASE=$(wrap systemctl "if [ \"\$1\" = enable ] && ${new_live}; then return 1; fi")"
stops_at "OpenAlgo does not answer" stopped "main is not answering on port 5000" \
    "CASE=wait_for_app() { ! ${new_live}; }"
stops_at "the session is lost while OpenAlgo starts" stopped - \
    "CASE=wait_for_app() { ! ${new_live} || { exec 2>&-; kill -HUP \$\$; sleep 1; }; }"
stops_at "the domain cannot be saved" stopped "Could not save the new domain" \
    'CASE=mv() { case "$*" in *.moving*) return 1 ;; esac; command mv "$@"; }'
stops_at "a second signal arrives while the old domain is put back" stopped "main is not answering on port 5000" \
    "CASE=wait_for_app() { ! ${new_live}; }; $(wrap stop_instance "! ${new_live} || { echo x >> \"\${T}/signalled\"; kill -TERM \$\$; }")"
[ -s "${tmp}/signalled" ] || bad "No second signal was sent."

on_old_domain
: > "${tmp}/broken"
if ! move && [ -z "$(did)" ] && said "nginx refuses its settings as they are now" && [ -z "$(wrong_for "$old")" ]; then
    ok "nginx broken before the move: nothing is touched"
else
    bad "A move went on with a broken nginx."
fi

# ---- What cannot be put back is named, and either domain can still be had.
stuck='real=$(declare -f run_server_command); eval "real_${real}"
    run_server_command() { [ "$4" = show ] || ! grep -q "https://new" "${T}/app/main/host_server" || return 1; real_run_server_command "$@"; }'
for way in "$new" "$old"; do
    on_old_domain
    if ! CASE="$stuck" move && said "Not everything could be put back" && said "its server address" \
        && ! said "its feed address" && [ -f "${tmp}/etc/main.domain.moving" ] && move "$way" \
        && said "An earlier move of main from ${old} to ${new} did not finish" && [ -z "$(wrong_for "$way")" ] && old_site_kept; then
        ok "what could not be put back is named; the next run moves it to ${way}"
    else
        bad "After an undo that failed, a move to ${way} did not work: $(wrong_for "$way")"
    fi
done
# ---- Power lost, or the script killed, at any point: nothing runs the undo.
for at in 'https://new' 'wss://new'; do
    for way in "$new" "$old"; do
        on_old_domain
        if ! CASE="$(wrap run_server_command "case \"\$*\" in *${at}*) kill -KILL \$\$ ;; esac")" move \
            && move "$way" && [ -z "$(wrong_for "$way")" ] && old_site_kept; then
            ok "killed at ${at}: the next run moves it to ${way}"
        else
            bad "Killed at ${at}, a move to ${way} did not work: $(wrong_for "$way")"
        fi
    done
done
# A run that stops before it touches anything does not forget the unfinished
# move of the one before.
on_old_domain
if ! CASE="$(wrap run_server_command 'case "$*" in *wss://new*) kill -KILL $$ ;; esac')" move \
    && ! CERTIFICATE=refused move && said "the earlier move of main is still unfinished" \
    && [ -f "${tmp}/etc/main.domain.moving" ] && move && [ -z "$(wrong_for "$new")" ]; then
    ok "an unfinished move stays marked until a run ends it"
else
    bad "An unfinished move was forgotten: $(wrong_for "$new")"
fi

# ---- A server 1.0.14's change-domain.sh left half-moved: nginx on the new
# domain, the app on the old one, the only copy of the old site beside it.
half_moved() {
    on_old_domain
    cp "${tmp}/sites/openalgo-main" "$kept"
    site_for "$new" > "${tmp}/sites/openalgo-main"
    cp "${tmp}/sites/openalgo-main" "${tmp}/live/openalgo-main"
}
half_moved
if move && [ -z "$(wrong_for "$new")" ] && old_site_kept; then
    ok "a half-moved server: the same command finishes, the copy of the old site untouched"
else
    bad "A half-moved server was not finished: $(wrong_for "$new")"
fi
half_moved
if ! CASE="wait_for_app() { ! ${new_live}; }" move && [ -z "$(wrong_for "$old")" ] && old_site_kept; then
    ok "a half-moved server: a move that fails puts the old domain back"
else
    bad "A half-moved server's failed move left neither domain: $(wrong_for "$old")"
fi
half_moved
if move "$old" && [ -z "$(wrong_for "$old")" ]; then
    ok "a half-moved server goes back to its old domain"
else
    bad "A half-moved server did not go back: $(wrong_for "$old")"
fi

# ---- An instance that was stopped stays stopped when the move fails; one
# taken offline (its open setup form) is not moved at all.
on_old_domain
rm "${tmp}/running/main"
if ! SERVER_FAILS='config set websocket_url wss://new*' move && [ "$(wrong_for "$old")" = "OpenAlgo is stopped" ] \
    && said "Nothing was moved: main is on ${old} as before" && ! called "start main"; then
    ok "a stopped instance stays stopped when its move fails"
else
    bad "A failed move of a stopped instance: $(wrong_for "$old")"
fi
on_old_domain
mkdir "${tmp}/etc/offline"
: > "${tmp}/etc/offline/main"
if ! move && [ -z "$(did)" ] && said "main was taken offline"; then
    ok "an instance taken offline is not moved"
else
    bad "An instance taken offline was moved."
fi

# ---- A Docker instance, moved and put back.
instance=algo-example-com
on_old_domain
if move && [ -z "$(wrong_for "$new")" ]; then
    ok "a Docker instance moves"
else
    bad "A Docker instance did not move: $(wrong_for "$new")"
fi
on_old_domain
if ! SERVER_FAILS='config set websocket_url wss://new*' move && [ -z "$(wrong_for "$old")" ] && said "${instance} serves ${old} as before"; then
    ok "a Docker instance whose move fails is put back"
else
    bad "A Docker instance was not put back: $(wrong_for "$old")"
fi

exit "$fail"
