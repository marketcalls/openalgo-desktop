#!/usr/bin/env bash
# CI (server.yml, server-docker): what the server image is, read from its
# config, history and files, since it has no shell to ask
# (docs/server-build.md, W10 and the checklist).
#
#   server/ci/check-image.sh <image>

set -euo pipefail
image="${1:?give the image}"
fail=0
bad() { echo "::error::$1"; fail=1; }
field() { docker image inspect -f "$1" "$image"; }

[ "$(field '{{.Config.User}}')" = "1000:1000" ] || bad "The image's user is '$(field '{{.Config.User}}')', not 1000:1000."
[ "$(field '{{json .Config.Entrypoint}}')" = '["openalgo-server"]' ] || bad "Entrypoint is $(field '{{json .Config.Entrypoint}}')."
[ "$(field '{{json .Config.Healthcheck.Test}}')" = '["CMD","openalgo-server","status","--health"]' ] \
    || bad "Healthcheck is $(field '{{json .Config.Healthcheck.Test}}'), not the binary's own."
[ "$(field '{{.Config.StopSignal}}')" = "SIGTERM" ] || bad "Stop signal is '$(field '{{.Config.StopSignal}}')'."
[ "$(field '{{index .Config.Labels "org.opencontainers.image.source"}}')" = "https://github.com/marketcalls/openalgo-desktop" ] \
    || bad "The source label does not link the package to this repository."

# No secret in the environment, the labels or the build history.
secretish='(KEY|TOKEN|SECRET|PASSWORD|PASSWD|CREDENTIAL|APIKEY)'
if field '{{range .Config.Env}}{{println .}}{{end}}' | cut -d= -f1 | grep -Ei "$secretish"; then
    bad "The image's environment names a secret (above)."
fi
if docker history --no-trunc --format '{{.CreatedBy}}' "$image" | grep -Ei "${secretish}[A-Z_]*=" ; then
    bad "The build history sets something named like a secret (above)."
fi

# The files: no shell, no package manager, no setuid or setgid file; /data
# owner-only for 1000:1000; the binary root's.
cid=$(docker create "$image")
trap 'docker rm -f "$cid" >/dev/null' EXIT
listing=$(mktemp)
docker export "$cid" | tar -tv > "$listing"
paths() { awk '{print $6}' "$listing"; }
if paths | grep -E '^(usr/)?s?bin/(sh|bash|dash|ash|busybox|zsh)$'; then bad "The image has a shell (above)."; fi
if paths | grep -E '^(usr/)?s?bin/(apt|apt-get|dpkg|apk|yum|dnf|rpm|pip3?|curl|wget)$'; then
    bad "The image has a package manager or downloader (above)."
fi
if awk '$1 ~ /^-..[sS]|^-.....[sS]/' "$listing" | grep .; then bad "The image has setuid or setgid files (above)."; fi
grep -E ' data/?$' "$listing" | grep -q '^drwx------ 1000/1000 ' || bad "/data is not owner-only for 1000:1000: $(grep -E ' data/?$' "$listing")"
grep -E ' usr/bin/openalgo-server$' "$listing" | grep -q '^-rwxr-xr-x 0/0 ' \
    || bad "The binary is not root's and 0755: $(grep -E ' usr/bin/openalgo-server$' "$listing")"
echo "Image files: $(wc -l < "$listing") entries"

# The binary carries the OpenScript strategy engine (the frontend stage's
# npm run build makes dist/runner-embedded.js; without it every live
# strategy start is refused).
binary_copy=$(mktemp)
docker cp "${cid}:/usr/bin/openalgo-server" "$binary_copy"
"$(dirname "$0")/check-engine.sh" "$binary_copy" || fail=1
rm -f "$binary_copy"

exit "$fail"
