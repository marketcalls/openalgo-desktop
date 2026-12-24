#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the host rules in
# server/install/lib/common.sh that decide from text the server gives them:
# which SSH ports the firewall lets in (valid_ssh_ports and ssh_ports, from
# `sshd -T` and ssh.socket only), which addresses are Cloudflare's proxy (address_in_ranges with
# OPENALGO_CLOUDFLARE_RANGES), whether security updates install by
# themselves (setup_security_updates), and when fail2ban may watch an OpenAlgo
# site's sign-in and which proxies it must never ban (proxy_sources,
# networks_cover, site_signin_sources, and real_ip_files with
# real_ip_elsewhere for a setting outside the OpenAlgo sites; Cloudflare's
# in setup_fail2ban).
#
#   server/ci/test-host-rules.sh

set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source-path=SCRIPTDIR source=../install/lib/common.sh
. "${here}/../install/lib/common.sh"

fail=0
same() {
    local what="$1" got="$2" want="$3"
    if [ "$got" = "$want" ]; then
        echo "ok: ${what}"
    else
        echo "::error::${what}: got '${got}', not '${want}'."
        fail=1
    fi
}

ports() { printf '%b' "$1" | valid_ssh_ports | tr '\n' ' '; }
same "the default port" "$(ports 'port 22\n')" "22 "
same "a moved port, twice listed" "$(ports 'port 2222\nport 22\nport 2222\n')" "22 2222 "
same "no port at all" "$(ports 'permitrootlogin yes\n')" ""
same "0, too large, not a number" "$(ports 'port 0\nport 65536\nport 99999\nport 22x\nport -1\nport 2a\n')" ""
same "the edges" "$(ports 'port 1\nport 65535\n')" "1 65535 "
same "a leading zero is the number" "$(ports 'port 022\n')" "22 "
same "another setting named like port" "$(ports 'ports 80\nlistenaddresses 0.0.0.0:443\n')" ""
same "ports of the listen addresses" \
    "$(ports 'port 22\nlistenaddress 0.0.0.0:2222\nlistenaddress [::]:2222\nlistenaddress [fe80::1%%eth0]:2200 rdomain vrf1\n')" "22 2200 2222 "
same "a listen address on loopback" "$(ports 'listenaddress 127.0.0.1:2222\nlistenaddress [::1]:2222\n')" ""
same "a listen address without a usable port" \
    "$(ports 'listenaddress ::1\nlistenaddress 0.0.0.0\nlistenaddress 0.0.0.0:0\nlistenaddress [::]:70000\nlistenaddress [::]\n')" ""
# systemd listening for SSH: the ports of ssh.socket, only while it is on.
sshd_settings() { echo "port 22"; }
SOCKET=on
systemctl() {
    case "$*" in
        "is-active --quiet ssh.socket") [ "$SOCKET" = on ] ;;
        "show ssh.socket -p Listen --value") printf '0.0.0.0:2222 (Stream)\n[::]:2200 (Stream)\n/run/ssh.sock (Stream)\n[::]:9 (Datagram)\n' ;;
        *) return 1 ;;
    esac
}
same "the ports of ssh.socket" "$(ssh_ports | tr '\n' ' ')" "22 2200 2222 "
same "fail2ban closes every SSH port" "$(fail2ban_jails 127.0.0.1/8 0 | grep '^port')" "port = ssh,2200,2222"
SOCKET=off
same "fail2ban with SSH on 22 alone" "$(fail2ban_jails 127.0.0.1/8 0 | grep '^port')" "port = ssh"
same "ssh.socket off" "$(ssh_ports | tr '\n' ' ')" "22 "
# ufw is only ever added to: every SSH port let in before it is turned on.
SOCKET=on
ufw() { echo "ufw $*" >&3; }
rules=$( { setup_firewall 3>&1 > /dev/null 2>&1; } | tr '\n' ';')
same "the firewall's rules" "$rules" \
    "ufw default deny incoming;ufw default allow outgoing;ufw allow OpenSSH;ufw allow 2200/tcp;ufw allow 2222/tcp;ufw allow Nginx Full;ufw --force enable;"
unset -f ufw systemctl sshd_settings

# Automatic security updates, read from more text than a pipe holds with the
# line that matters first: a reader that stops at the match (grep -q in a
# pipe) kills the writer, and pipefail then turns the match into none.
long() { local i; echo "$1"; for ((i = 0; i < 4000; i++)); do echo "APT::Some::Other::Setting::Number${i} \"a value of ordinary length\";"; done; }
dpkg-query() { long 'install ok installed'; }
apt-config() { long "APT::Periodic::Unattended-Upgrade \"${DAILY}\";"; }
apt_install() { echo "apt_install $*"; }
put_host_file() { cat > /dev/null; return 1; }
systemctl() { return 0; }
updates() {
    HOST_NOTES=()
    # In this shell's own pipefail, as in an install.
    setup_security_updates 2>&1 | grep -v '^$' | grep -v 'Automatic security updates (' || true
    HOST_NOTES=()
    setup_security_updates > /dev/null 2>&1
    echo "${HOST_NOTES[*]:-no note}"
}
DAILY=1
same "security updates on: said so, with no warning" "$(updates)" \
    "Security updates install by themselves every day (security fixes only; the server never reboots by itself, and OpenAlgo and Docker are never restarted by an update)."
DAILY=0
same "security updates turned off by another file: the warning" "$(updates | sed 's/ (see:.*//')" \
    "Another file in /etc/apt/apt.conf.d turns automatic updates off, and it was left alone
no note"
unset -f long dpkg-query apt-config apt_install put_host_file systemctl updates

cloudflare() {
    # shellcheck disable=SC2086 # one argument per range
    if address_in_ranges "$1" $OPENALGO_CLOUDFLARE_RANGES; then echo yes; else echo no; fi
}
same "a Cloudflare IPv4 edge" "$(cloudflare 104.21.32.1)" yes
same "another Cloudflare IPv4 edge" "$(cloudflare 172.67.150.10)" yes
same "a Cloudflare IPv6 edge" "$(cloudflare 2606:4700:3030::6815:2001)" yes
same "a server's own address" "$(cloudflare 203.0.113.7)" no
same "loopback (CI's domain)" "$(cloudflare 127.0.0.1)" no
same "an IPv6 server" "$(cloudflare 2001:db8::1)" no
same "not an address" "$(cloudflare not-an-address)" no

same "proxies: unix sockets and names dropped" "$(proxy_sources unix: unix:/run/x.sock proxy.example 10.0.0.0/8 192.0.2.7)" "10.0.0.0/8 192.0.2.7/32"
same "proxies: none" "$(proxy_sources)" ""
refused() { if proxy_sources "$@" >/dev/null; then echo accepted; else echo refused; fi; }
same "proxies: every IPv4 address" "$(refused 0.0.0.0/0)" refused
same "proxies: every IPv6 address" "$(refused ::/0)" refused
same "proxies: wider than /8" "$(refused 10.0.0.0/8 64.0.0.0/7)" refused
same "proxies: wider than /16 (IPv6)" "$(refused 2001::/15)" refused
same "proxies: /16 (IPv6)" "$(refused 2001:db8::/16)" accepted

covers() { if networks_cover "$@"; then echo yes; else echo no; fi; }
# shellcheck disable=SC2086 # one argument per range
same "Cloudflare's list covers itself" "$(covers $OPENALGO_CLOUDFLARE_RANGES -- $OPENALGO_CLOUDFLARE_RANGES)" yes
# shellcheck disable=SC2086
same "one Cloudflare range missing" "$(covers ${OPENALGO_CLOUDFLARE_RANGES#* } -- $OPENALGO_CLOUDFLARE_RANGES)" no
# shellcheck disable=SC2086
same "nothing covers nothing set" "$(covers -- $OPENALGO_CLOUDFLARE_RANGES)" no

# A site's own settings decide; the DNS answer is stood in for.
site_dir=$(mktemp -d)
trap 'rm -rf "$site_dir"' EXIT
CLOUDFLARE_DOMAIN=cf.example
domain_behind_cloudflare() { [ "$1" = "$CLOUDFLARE_DOMAIN" ]; }
site() {
    local name="$1"
    shift
    printf 'server {\n    server_name x;\n' > "${site_dir}/${name}"
    printf '    %s\n' "$@" >> "${site_dir}/${name}"
    printf '}\n' >> "${site_dir}/${name}"
    echo "${site_dir}/${name}"
}
watch() { local out; if out=$(site_signin_sources "$@" 2>/dev/null); then echo "yes:${out}"; else echo no; fi; }
cf_lines=()
for r in $OPENALGO_CLOUDFLARE_RANGES; do cf_lines+=("set_real_ip_from ${r};"); done
same "no proxy, no real_ip" "$(watch direct.example "$(site direct)")" "yes:"
same "Cloudflare without real_ip" "$(watch cf.example "$(site cf-plain)")" no
# shellcheck disable=SC2086 # one argument per range
same "Cloudflare with its header and every range" \
    "$(watch cf.example "$(site cf-full 'real_ip_header CF-Connecting-IP;' "${cf_lines[@]}")")" \
    "yes:$(proxy_sources $OPENALGO_CLOUDFLARE_RANGES)"
same "Cloudflare with every range but another header" \
    "$(watch cf.example "$(site cf-xff 'real_ip_header X-Forwarded-For;' "${cf_lines[@]}")")" no
printf '%s\n' 'real_ip_header CF-Connecting-IP;' "${cf_lines[@]}" > "${site_dir}/main.cloudflare"
same "Cloudflare turned on with openalgo-ctl" \
    "$(watch cf.example "$(site cf-plain)" "${site_dir}/main.cloudflare")" "$(watch cf.example "${site_dir}/cf-full")"
same "Cloudflare not turned on with openalgo-ctl" "$(watch cf.example "$(site cf-plain)" "${site_dir}/none.cloudflare")" no
same "Cloudflare with its header and a range missing" \
    "$(watch cf.example "$(site cf-part 'real_ip_header CF-Connecting-IP;' "${cf_lines[@]:1}")")" no
same "Cloudflare with its header and every address trusted" \
    "$(watch cf.example "$(site cf-all 'real_ip_header CF-Connecting-IP;' 'set_real_ip_from 0.0.0.0/0;')")" no
same "no proxy but every address trusted" "$(watch direct.example "$(site direct-all 'set_real_ip_from 0.0.0.0/0;')")" no
same "an own proxy, with a socket and a name dropped" \
    "$(watch direct.example "$(site own 'set_real_ip_from 10.1.0.0/16;' 'set_real_ip_from unix:;' 'set_real_ip_from lb.example;')")" \
    "yes:10.1.0.0/16"
same "no site file" "$(watch direct.example "${site_dir}/missing")" no

# real_ip anywhere but the OpenAlgo sites (nginx -T output) keeps the jail off.
nginx_t() {
    printf '# configuration file /etc/nginx/nginx.conf:\nhttp {\n    # set_real_ip_from 10.0.0.0/8;\n    include /etc/nginx/conf.d/*.conf;\n}\n\n'
    # shellcheck disable=SC2016 # nginx's own variable
    printf '# configuration file /etc/nginx/conf.d/openalgo-http.conf:\nlimit_req_zone $binary_remote_addr zone=openalgo_api:10m rate=100r/s;\n\n'
    printf '# configuration file %s:\nserver {\n    set_real_ip_from 10.1.0.0/16;\n}\n\n' "${site_dir}/own"
    printf '%b' "${1:-}"
}
same "real_ip only in the site" "$(real_ip_files <<< "$(nginx_t)")" "${site_dir}/own"
same "the site's own real_ip is not elsewhere" \
    "$(real_ip_elsewhere "$(real_ip_files <<< "$(nginx_t)")" "${site_dir}/own")" ""
same "real_ip at the http level" \
    "$(real_ip_elsewhere "$(real_ip_files <<< "$(nginx_t '# configuration file /etc/nginx/conf.d/cloudflare.conf:\nreal_ip_header CF-Connecting-IP;\n')")" "${site_dir}/own")" \
    /etc/nginx/conf.d/cloudflare.conf
same "real_ip after a brace on one line" \
    "$(real_ip_elsewhere "$(real_ip_files <<< "$(nginx_t '# configuration file /etc/nginx/x.conf:\nhttp { set_real_ip_from 0.0.0.0/0; }\n')")" "${site_dir}/own")" \
    /etc/nginx/x.conf
same "the site reached through a link" \
    "$(ln -s "${site_dir}/own" "${site_dir}/enabled-own" && real_ip_elsewhere "${site_dir}/enabled-own" "${site_dir}/own")" ""
same "no site to compare with" "$(real_ip_elsewhere "${site_dir}/own")" "${site_dir}/own"

# Cloudflare's proxy is never banned at the sign-in, whether or not a site is
# behind it, and SSH's jail is as it was: setup_fail2ban with a yes to both.
apt_install() { :; }
ssh_client_address() { echo 203.0.113.5; }
SIGNIN_JAIL=yes
signin_jail_wanted() { [ "$SIGNIN_JAIL" = yes ] && echo "10.1.0.0/16 "; }
fail2ban-client() { :; }
curl() { return 6; }
put_host_file() { cat > "${site_dir}/$(basename "$1")"; }
setup() { (ANSWER_FAIL2BAN=y; setup_fail2ban) > /dev/null 2>&1; }
ignored() { sed -n "/^\[$1\]/,/^\$/s/^ignoreip = //p" "${site_dir}/openalgo.conf"; }
SOCKET=off
systemctl() { return 0; }
setup
same "the sign-in jail spares Cloudflare" "$(ignored openalgo-signin)" "127.0.0.1/8 ::1 203.0.113.5 10.1.0.0/16 ${OPENALGO_CLOUDFLARE_RANGES}"
same "the SSH jail does not" "$(ignored sshd)" "127.0.0.1/8 ::1 203.0.113.5"
cloudflare_published() { echo "104.16.0.0/13 2400:cb00::/32"; }
setup
same "with the list Cloudflare publishes now" "$(ignored openalgo-signin)" "127.0.0.1/8 ::1 203.0.113.5 10.1.0.0/16 104.16.0.0/13 2400:cb00::/32"
# Run again while Cloudflare does not answer: the jail keeps the list it has.
OPENALGO_JAIL_FILE="${site_dir}/openalgo.conf"
cloudflare_published() { :; }
setup
same "without an answer, the list the jail has" "$(ignored openalgo-signin)" "127.0.0.1/8 ::1 203.0.113.5 10.1.0.0/16 104.16.0.0/13 2400:cb00::/32"
SIGNIN_JAIL=no
setup
same "without the sign-in jail there is no such list" "$(grep -c "104.16.0.0" "${site_dir}/openalgo.conf")" 0

exit "$fail"
