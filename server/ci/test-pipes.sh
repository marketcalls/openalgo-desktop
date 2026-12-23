#!/usr/bin/env bash
# CI (server.yml, server-shellcheck): no script of the server build pipes
# into a command that stops reading early (grep -q, grep -m, head, awk with
# exit, sed with q). The writer is then killed by SIGPIPE when it still has
# something to write, and under pipefail the pipeline fails although the
# text was found: the installer of 1.0.14 said that automatic security
# updates were off on servers where they were on, in 6 runs of 10. Read the
# output first, then match it (server/install/lib/common.sh).
#
#   server/ci/test-pipes.sh [file...]     the server build's own by default

set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

# A pipe (not ||), then the reader, sudo before it or not. Read from files
# such a command is fine: only what stands after a pipe counts, on the same
# line or on the next one.
early_reader='(^|[^|])\|[[:space:]]*(sudo[[:space:]]+)?((e|f)?grep[[:space:]]+(-[-A-Za-z]+[[:space:]]+)*-([A-Za-z]*[qm]|-quiet|-silent|-max-count)|head([[:space:]]|$)|awk[[:space:]].*exit|sed[[:space:]].*([0-9$/;{]|[[:space:]])q([;}'"'"'"[:space:]]|$))'

# The lines of <file> with such a pipe, comments left out and a line that
# ends in a pipe or a backslash joined with the next.
early_pipes() {
    awk '
        /^[[:space:]]*#/ { next }
        # A workflow step of several lines (run: |), not a pipe.
        /^[-[:space:]]*[a-z_]+: [|>][-+]?$/ { next }
        { line = held $0; at = held == "" ? NR : at }
        /(\\|\|)[[:space:]]*$/ { sub(/\\[[:space:]]*$/, "", line); held = line " "; next }
        { print at ": " line; held = "" }
        END { if (held != "") print at ": " held }
    ' "$1" | grep -E "$early_reader" || true
}

fail=0
# The rule itself first: what it must refuse and what it must let through.
samples=$(mktemp)
trap 'rm -f "$samples"' EXIT
refused=0
while IFS= read -r line; do
    printf '%b\n' "$line" > "$samples"
    if [ -n "$(early_pipes "$samples")" ]; then
        refused=$((refused + 1))
    else
        echo "::error::Not refused: ${line}"
        fail=1
    fi
done <<'BAD'
if apt-config dump 2>/dev/null | grep -qx 'x "1";'; then
ufw status | sudo grep -q active
nginx -T |\n    grep -Eq real_ip
docker ps \\\n    | grep -m1 x
docker ps | grep -i -m 1 x
one | grep x | head -n 1
one | head
gpg --show-keys | awk -F: '$1 == "fpr" { print $10; exit }'
sort x | sed -n '1p;q'
sort x | sed 5q
BAD
while IFS= read -r line; do
    printf '%b\n' "$line" > "$samples"
    if [ -n "$(early_pipes "$samples")" ]; then
        echo "::error::Refused, but reads everything or reads a file: ${line}"
        fail=1
    fi
done <<'GOOD'
grep -q x "$file" || grep -q y "$file"
[ -f x ] \\\n    || grep -q y "$file"
run: |\n    grep -q x "$file"
grep -qx 'x' <<< "$have"
one | grep -c x
one | grep -v quiet | sed -n 1p
one | sed 's/q/r/'
head -c 18 /dev/urandom | base64 | tr -dc 'A-Za-z0-9'
awk '$0 ~ re {print NR; exit}' "$1"
# one | grep -q x
GOOD
[ "$refused" -eq 10 ] || fail=1

if [ $# -eq 0 ]; then
    set -- server/install/*.sh server/install/openalgo-ctl server/install/lib/common.sh server/packaging/build-deb.sh \
        server/packaging/debian/postinst server/packaging/debian/prerm server/packaging/debian/postrm server/ci/*.sh \
        .github/workflows/server.yml .github/workflows/server-image-latest.yml
fi
for file in "$@"; do
    # Its own samples are what it refuses.
    [ "$file" != server/ci/test-pipes.sh ] || continue
    found=$(early_pipes "$file")
    [ -n "$found" ] || continue
    while IFS= read -r line; do
        echo "::error file=${file}::${file}:${line}"
    done <<< "$found"
    fail=1
done
[ "$fail" -ne 0 ] || echo "ok: no pipe into a command that stops reading early ($# files)"
exit "$fail"
