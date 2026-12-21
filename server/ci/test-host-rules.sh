#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): the host rules in
# server/install/lib/common.sh that decide from text the server gives them:
# which SSH ports the firewall lets in (valid_ssh_ports, from `sshd -T`
# only) and which addresses are Cloudflare's proxy (address_in_ranges with
# OPENALGO_CLOUDFLARE_RANGES), where fail2ban must not watch the sign-in.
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

exit "$fail"
