#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): which /etc/os-release ID and
# VERSION_ID the native install accepts (os_release_supported in
# server/install/lib/common.sh): 0 tested, 1 newer and accepted with a
# note, 2 refused.
#
#   server/ci/test-os-release.sh

set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source-path=SCRIPTDIR source=../install/lib/common.sh
. "${here}/../install/lib/common.sh"

fail=0
expect() {
    local id="$1" version="$2" want="$3" got=0
    os_release_supported "$id" "$version" || got=$?
    if [ "$got" = "$want" ]; then
        echo "ok: ${id} '${version}' -> ${got}"
    else
        echo "::error::${id} '${version}' gave ${got}, not ${want}."
        fail=1
    fi
}

# The releases CI installs on.
expect ubuntu 22.04 0
expect ubuntu 24.04 0
expect debian 12 0
expect debian 13 0
# Newer releases, interim ones included: accepted with a note.
expect ubuntu 22.10 1
expect ubuntu 24.10 1
expect ubuntu 25.04 1
expect ubuntu 26.04 1
expect ubuntu 26.10 1
expect ubuntu 28.04 1
expect ubuntu 100.04 1
expect debian 14 1
expect debian 15 1
# Older releases, other systems and versions that are not numbers.
expect ubuntu 20.04 2
expect ubuntu 21.10 2
expect ubuntu 18.04 2
expect debian 11 2
expect debian 10 2
expect debian "" 2
expect ubuntu "" 2
expect ubuntu 24 2
expect ubuntu 24.04.1 2
expect ubuntu "26.04 LTS" 2
expect debian 13.1 2
expect debian sid 2
expect ubuntu 08.04 2
expect linuxmint 22 2
expect fedora 41 2
expect "" "" 2

exit "$fail"
