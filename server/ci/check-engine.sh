#!/usr/bin/env bash
# CI (server.yml, server-deb and server-docker): the release binary carries
# the OpenScript strategy engine, dist/runner-embedded.js
# (docs/server-build.md, W4). A binary built without it starts and serves,
# but refuses every live strategy start ("built without its strategy
# engine"), so this check stands in until a smoke can sign in and start one.
#
#   server/ci/check-engine.sh <binary> [dist/runner-embedded.js]
#
# With the bundle (the .deb, built beside it): the binary holds the bundle's
# exact bytes. Without it (the image, built inside Docker): the binary holds
# the bundle's opening, which no Rust source of the app contains.

set -euo pipefail
binary="${1:?give the binary}"
bundle="${2:-}"
marker='var openalgoRunner=(function('

[ -s "$binary" ] || { echo "::error::No binary at ${binary}."; exit 1; }

if [ -n "$bundle" ]; then
    [ -s "$bundle" ] || { echo "::error::${bundle} is missing or empty: npm run build did not build the runner bundle."; exit 1; }
    [ "$(head -c "${#marker}" "$bundle")" = "$marker" ] \
        || { echo "::error::${bundle} does not start with '${marker}'; update the marker in $0."; exit 1; }
    if ! python3 -I -c 'import sys; sys.exit(0 if open(sys.argv[2], "rb").read() in open(sys.argv[1], "rb").read() else 1)' "$binary" "$bundle"; then
        echo "::error::${binary} does not embed ${bundle}: live strategy starts would be refused."
        exit 1
    fi
    echo "The binary embeds ${bundle} ($(wc -c < "$bundle") bytes)."
    exit 0
fi

if ! LC_ALL=C grep -aqF "$marker" "$binary"; then
    echo "::error::${binary} does not embed the runner bundle: live strategy starts would be refused."
    exit 1
fi
echo "The binary embeds the runner bundle."
