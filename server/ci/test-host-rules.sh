#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the host rules in
# server/install/lib/common.sh that decide from text the server gives them:
# which SSH ports the firewall lets in (valid_ssh_ports, from `sshd -T`
# only), which addresses are Cloudflare's proxy (address_in_ranges with
# OPENALGO_CLOUDFLARE_RANGES), and when fail2ban may watch an OpenAlgo
# site's sign-in and which proxies it must never ban (proxy_sources,
# networks_cover, site_signin_sources, and real_ip_files with
# real_ip_elsewhere for a setting outside the OpenAlgo sites).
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
same "another setting named like port" "$(ports 'ports 80\nlistenaddress 0.0.0.0:443\n')" ""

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
watch() { local out; if out=$(site_signin_sources "$1" "$2" 2>/dev/null); then echo "yes:${out}"; else echo no; fi; }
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

exit "$fail"
