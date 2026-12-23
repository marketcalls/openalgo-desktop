#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the installers and openalgo-ctl from
# their first line to their last, on a stubbed host (stub-host.sh).
# change-domain.sh, step by step: test-change-domain.sh.
#
#   server/ci/test-installers.sh

# The stubs are called by the scripts under test, which also expand CASE.
# shellcheck disable=SC2329,SC2016
set -euo pipefail
# shellcheck source-path=SCRIPTDIR source=stub-host.sh
. "$(dirname "${BASH_SOURCE[0]}")/stub-host.sh"

# ---- fail2ban answered yes under sudo, which passes neither SSH_CLIENT nor
# SSH_CONNECTION on, with no login record either.
unset SSH_CLIENT SSH_CONNECTION
fail2ban='ANSWER_FAIL2BAN=y; who() { return 1; }; signin_jail_wanted() { return 1; }'
fresh
if CASE="$fail2ban" run install.sh --yes --domain algo.example.com \
    && called "start main" && called "put_host_file /etc/fail2ban/jail.d/openalgo.conf" \
    && said "Your SSH address could not be found" && said "Open https://algo.example.com/setup now"; then
    ok "fail2ban without an SSH address, then OpenAlgo is started"
else
    bad "install.sh with fail2ban and no SSH_CLIENT did not finish."
fi
# The address when there is one: SSH's own variables, else the login record.
address='ssh_client_address; echo; exit'
if CASE="$address" SSH_CLIENT="203.0.113.7 50000 22" run install.sh && said 203.0.113.7 \
    && CASE="$address" SSH_CONNECTION="2001:db8::7 50000 2001:db8::1 22" run install.sh && said 2001:db8::7 \
    && CASE="who() { echo 'trader pts/0 2026-12-22 09:00 (198.51.100.4)'; }; ${address}" run install.sh && said 198.51.100.4; then
    ok "the SSH address from SSH_CLIENT, SSH_CONNECTION or the login record"
else
    bad "ssh_client_address did not find the SSH address."
fi
if CASE="who() { return 1; }; ssh_client_address; echo went on; exit" run install.sh && said "went on"; then
    ok "no SSH address and no login record is not an error"
else
    bad "ssh_client_address failed without an SSH address."
fi
# The same on a terminal, every question asked and answered (on-terminal.py,
# which smoke-native.sh uses for a real install).
printf '%s\t%s\n' "time zone" y "one-time setup link" n "Set up fail2ban" y "Also ban addresses" n "root can sign in" n \
    > "${tmp}/answers"
fresh
if CASE='timedatectl() { echo UTC; }; signin_jail_wanted() { answered_or_ask "$ANSWER_SIGNIN_JAIL" "$SIGNIN_JAIL_QUESTION" n; }' \
    T="$tmp" python3 "${here}/on-terminal.py" "${tmp}/answers" -- bash "${tmp}/run/install.sh" --domain algo.example.com --no-tls \
    > "${tmp}/said" 2>&1 && called "put_host_file /etc/fail2ban/jail.d/openalgo.conf" && called "start main" \
    && ! called "put_host_file /etc/fail2ban/filter.d/openalgo-signin.conf" && said "Open https://algo.example.com/setup now"; then
    ok "install.sh on a terminal, with yes to fail2ban"
else
    bad "install.sh on a terminal with yes to fail2ban did not finish."
fi

# ---- install-docker.sh downloaded on its own: every run after the first
# works from the common.sh the first one installed.
repo="$(cd "${here}/../.." && pwd)"
package="${tmp}/release/usr/share/openalgo-server"
mkdir -p "${package}/lib" "${tmp}/release/usr/bin" "${tmp}/downloaded/a/b"
cp "${install_dir}/lib/common.sh" "${package}/lib/"
cp "${install_dir}/lib/common.sh" "${tmp}/downloaded/a/b/common.sh"
cp -R "${repo}/server/nginx" "${repo}/docker-compose.yaml" "$package/"
cp "${install_dir}/openalgo-ctl" "${tmp}/release/usr/bin/"
fresh
echo "${tmp}/downloaded/a/b/common.sh" > "${tmp}/library"
if ! CERTIFICATE=refused run install-docker.sh --yes --domain algo.example.com \
    && said "Let's Encrypt did not issue a certificate" && [ -x "${tmp}/openalgo-ctl" ]; then
    ok "a first Docker install stopped by its certificate"
else
    bad "install-docker.sh did not stop at the refused certificate."
fi
echo "${tmp}/tools/lib/common.sh" > "${tmp}/library"
echo "# the next version's" >> "${package}/nginx/openalgo-http.conf"
if run install-docker.sh --yes --domain algo.example.com && called "start algo-example-com" \
    && said "Open https://algo.example.com/setup now" \
    && cmp -s "${package}/nginx/openalgo-http.conf" "${tmp}/tools/nginx/openalgo-http.conf"; then
    ok "the same command again carries on, with this version's files"
else
    bad "A second run of install-docker.sh did not carry on."
fi
if run install-docker.sh --yes --domain second.example.com && called "start second-example-com" \
    && grep -q '"127.0.0.1:5001:5000"' "${tmp}/opt/second-example-com/docker-compose.yaml"; then
    ok "a run for a second domain"
else
    bad "install-docker.sh did not set up a second domain."
fi
echo "${install_dir}/lib/common.sh" > "${tmp}/library"

# ---- Another web server on port 80: refused before anything is changed.
# nginx itself, on a server already set up, does not count.
for command in "install.sh --domain a.example.com" "install-docker.sh --domain a.example.com" \
    "install-multi.sh --site trader1=a.example.com"; do
    fresh
    # shellcheck disable=SC2086 # the script and its options
    if ! BUSY=apache2 run $command --yes && [ -z "$(did)" ] \
        && [ -z "$(find "${tmp}/etc" -mindepth 1)" ] && said "Port 80 is already in use by apache2"; then
        ok "${command%% *}: port 80 in use, nothing changed"
    else
        bad "${command%% *} changed the server although port 80 was in use."
    fi
done
fresh
if BUSY=nginx run install.sh --yes --domain algo.example.com && called "start main"; then
    ok "nginx on port 80 is ours"
else
    bad "install.sh took nginx for another program on port 80."
fi

# ---- An install cut short before the address was set: the next run sets it,
# since OpenAlgo refuses every request for a domain it was not given.
for script in install.sh install-docker.sh; do
    fresh
    if ! SERVER_FAILS="config set*" run "$script" --yes --domain algo.example.com && ! grep -q "^start [am]" "${tmp}/calls" \
        && run "$script" --yes --domain algo.example.com \
        && grep -q "^server .* config set host_server https://algo.example.com$" "${tmp}/calls" \
        && grep -q "^server .* config set websocket_url wss://algo.example.com/ws$" "${tmp}/calls" \
        && grep -q "^start [am]" "${tmp}/calls" && run "$script" --yes --domain algo.example.com \
        && ! grep -q "config set" "${tmp}/calls" && said "Nothing changed"; then
        ok "${script}: an address that was not set is set by the next run, once"
    else
        bad "${script} did not set the address of an instance cut short."
    fi
done

# ---- A scripted account with an empty password is refused with a reason,
# before anything is installed.
: > "${tmp}/empty"
for how in --admin-password-stdin "--admin-password-file ${tmp}/empty"; do
    fresh
    # shellcheck disable=SC2086 # the option and its file
    if ! CASE='stat() { echo "0 600"; }' STDIN="${tmp}/empty" run install.sh --yes --domain algo.example.com \
        --admin-user trader --admin-email trader@example.com $how && [ -z "$(did)" ] && said "needs at least 8 characters"; then
        ok "${how%% *}: an empty password is refused with a reason"
    else
        bad "${how%% *} with an empty password said nothing."
    fi
done

# ---- install-multi.sh: the email address is settled before anything is
# changed, and a domain in capitals is the same domain.
sites=(--site trader1=T1.Example.com --site trader2=t2.example.com)
fresh
if run install-multi.sh "${sites[@]}" --yes && called "setup_site trader1 t1.example.com admin@example.com" \
    && called "setup_site trader2 t2.example.com admin@example.com" && called "start trader1" && called "start trader2"; then
    ok "install-multi.sh: two sites, one address for Let's Encrypt"
else
    bad "install-multi.sh did not set up both sites."
fi
fresh
if ! run install-multi.sh "${sites[@]}" --yes --email nobody && [ -z "$(did)" ] && said '"nobody" is not an email address'; then
    ok "install-multi.sh: a bad --email changes nothing"
else
    bad "install-multi.sh changed the server before it refused a bad --email."
fi

# ---- update.sh and change-domain.sh restart OpenAlgo, so they refuse market
# hours, before anything is changed.
for time in 0029 0800 1015 2355; do
    for command in "update.sh --version 1.0.15" "change-domain.sh main --domain new.example.com --yes"; do
        existing
        # shellcheck disable=SC2086 # the script and its options
        if run_at="$time" CASE='date() { echo "$run_at"; }' run $command || [ -n "$(did)" ] \
            || ! said "It is ${time:0:2}:${time:2} IST"; then
            bad "${command%% *} ran at ${time} IST."
        fi
    done
done
existing
if run_at=0030 REAL_SITES=1 CASE='date() { echo "$run_at"; }' run change-domain.sh main --domain new.example.com --yes \
    && [ "$(cat "${tmp}/etc/main.domain")" = new.example.com ] && called "start main"; then
    ok "update.sh and change-domain.sh keep to 00:30 to 08:00 IST"
else
    bad "change-domain.sh did not move the instance at 00:30 IST."
fi

# ---- openalgo-ctl with a name it does not know, or none where there are two,
# stops there.
existing
cp "${tmp}/etc/main.conf" "${tmp}/etc/other.conf"
for command in status logs restart backup setup reset setup-link "two-factor on"; do
    # shellcheck disable=SC2086 # the command and its argument
    if run openalgo-ctl $command mian || [ -n "$(did)" ] || [ "$(cat "${tmp}/said")" != "Error: There is no instance called mian. See: openalgo-ctl list" ]; then
        bad "openalgo-ctl ${command} went on with an instance that is not there."
    fi
done
if ! run openalgo-ctl backup && [ -z "$(did)" ] && said "Name the instance: main other"; then
    ok "openalgo-ctl stops at a name it does not know"
else
    bad "openalgo-ctl backup without a name went on with two instances."
fi

# ---- An instance stopped for a backup or an account command is started
# again however the run ends.
half_copy='cp() { mkdir -p "$3"; : > "${3}/half"; echo "cp: No space left on device" >&2; return 1; }'
no_copies() { [ -z "$(find "${tmp}/backups" -mindepth 2)" ]; }
existing
if ! CASE="$half_copy" run openalgo-ctl backup main && [ "$(did)" = "stop main;start main;" ] \
    && said "Could not back up main" && said "Starting main again" && no_copies; then
    ok "openalgo-ctl backup that fails starts the instance again and keeps no half copy"
else
    bad "A failed openalgo-ctl backup left the instance stopped or half a copy."
fi
# A lost SSH session: the shell gets SIGHUP and its terminal is gone.
for command in setup "two-factor off" reset; do
    existing
    # shellcheck disable=SC2086 # the command and its argument
    if ! CASE='run_server_command() { call "server $3"; exec 2>&-; kill -HUP $$; sleep 1; }' run openalgo-ctl $command main \
        && [ "$(did)" = "stop main;server ${command% *};start main;" ]; then
        ok "openalgo-ctl ${command}: started again after a lost session"
    else
        bad "openalgo-ctl ${command} left the instance stopped after a lost session."
    fi
done
# Ctrl+C at the command's own question.
printf '%s\t%s\n' "you sign in again" y "New password" $'\003' > "${tmp}/answers"
existing
: > "${tmp}/calls"
if ! CASE='run_server_command() { call "server $3"; bash -c "read -r -p \"New password: \" x"; }' T="$tmp" \
    python3 "${here}/on-terminal.py" "${tmp}/answers" -- bash "${tmp}/run/openalgo-ctl" setup main > "${tmp}/said" 2>&1 \
    && [ "$(did)" = "stop main;server setup;start main;" ] && said "Starting main again"; then
    ok "openalgo-ctl setup: started again after Ctrl+C"
else
    bad "openalgo-ctl setup left the instance stopped after Ctrl+C."
fi
# One taken offline (kept_offline) stays off, and so does one that was not
# running.
existing
if ! CASE='run_server_command() { mkdir -p "${T}/etc/offline"; : > "${T}/etc/offline/main"; kill -TERM $$; sleep 1; }' \
    run openalgo-ctl setup main && [ "$(did)" = "stop main;" ] && said "main was taken offline"; then
    ok "an instance taken offline is not started again"
else
    bad "openalgo-ctl started an instance that is kept offline."
fi
existing
rm "${tmp}/running/main"
if ! CASE="$half_copy" run openalgo-ctl backup main && [ -z "$(did)" ]; then
    ok "a stopped instance stays stopped"
else
    bad "openalgo-ctl backup started an instance that was stopped."
fi
# update.sh: the second instance's copy fails, so nothing is updated and
# the first one's copy goes too.
existing
printf 'HTTP_PORT=5001\nWS_PORT=8766\n' > "${tmp}/etc/other.conf"
mkdir "${tmp}/data/other"
: > "${tmp}/running/other"
second_fails="cp() { case \"\$3\" in */other/*) ;; *) command cp \"\$@\"; return ;; esac; ${half_copy#*\{}"
if ! CASE="$second_fails"'; installed_version() { echo 1.0.14; }
    download_deb() { echo "/x/$1"; }; dpkg-deb() { echo 1.0.15; }; dpkg() { return 1; }; install_deb() { call install_deb; }' \
    run update.sh --version 1.0.15 --force && ! called install_deb && no_copies \
    && [ -e "${tmp}/running/main" ] && [ -e "${tmp}/running/other" ] && said "The backup of other failed, so nothing was updated."; then
    ok "update.sh whose backup fails keeps no copy and starts both instances"
else
    bad "update.sh with a failed backup kept a copy or left an instance stopped."
fi

exit "$fail"
