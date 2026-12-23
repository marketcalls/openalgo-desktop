#!/usr/bin/env bash
# CI (server.yml, server-docker): the image run with the reference compose
# file as a trader runs it (docs/server-build.md, W10 and the checklist).
# The image must be on this host as ghcr.io/marketcalls/openalgo-server:ci.
#
#   server/ci/smoke-docker.sh

set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "${here}/../.." && pwd)"
summary="${GITHUB_STEP_SUMMARY:-/dev/null}"
fail=0
bad() { echo "::error::$1"; fail=1; }
step() { echo; echo "=== $1"; }
# shellcheck source=pending-proxy.sh
# shellcheck source-path=SCRIPTDIR source=pending-proxy.sh
. "${here}/pending-proxy.sh"

work=$(mktemp -d)
cp "${repo}/docker-compose.yaml" "$work/"
cd "$work"
# The proxy's secret, as install-docker.sh writes it: 64 hex digits the
# image's user alone may read.
od -An -tx1 -N32 /dev/urandom | tr -d ' \n' > proxy-secret
sudo chown 1000:1000 proxy-secret
sudo chmod 0400 proxy-secret
export OPENALGO_VERSION=ci
if proxy_flag_pending docker run --rm "ghcr.io/marketcalls/openalgo-server:ci"; then
    cat > docker-compose.override.yaml <<'YAML'
services:
  openalgo-server:
    command: ["serve", "--data", "/data", "--http", "0.0.0.0:5000", "--ws", "0.0.0.0:8765"]
YAML
fi
trap 'docker compose logs --no-color --tail 200 || true; docker compose down -v || true; sudo rm -f "${work}/proxy-secret"' EXIT

healthy() {
    local state
    for _ in $(seq 1 80); do
        state=$(docker inspect -f '{{.State.Health.Status}}' openalgo-server 2>/dev/null || true)
        [ "$state" = healthy ] && return 0
        sleep 3
    done
    return 1
}

step "compose file"
docker compose config -q
docker compose config > config.txt
grep -Eq 'privileged: true|seccomp[:=]unconfined|apparmor[:=]unconfined|docker\.sock' config.txt \
    && bad "The compose file loosens the container's confinement."

step "config before the first start"
docker compose run --rm openalgo-server config --data /data set host_server https://openalgo.ci.test

step "up, healthy while locked"
docker compose up -d
healthy || bad "The container did not become healthy."
docker inspect -f '{{json .State.Health}}' openalgo-server
"${here}/check-container.sh" openalgo-server || fail=1
code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' -d '{}' http://127.0.0.1:5000/api/v1/ping || true)
[ "$code" = 503 ] || bad "/api/v1/ping answered ${code}, not the locked 503."
docker exec openalgo-server openalgo-server status --health || bad "status --health failed in the container."

step "docker stop within 45 s"
start=$(date +%s)
docker compose stop
took=$(( $(date +%s) - start ))
echo "docker stop: ${took} s, exit code $(docker inspect -f '{{.State.ExitCode}}' openalgo-server)" | tee -a "$summary"
[ "$took" -lt 45 ] || bad "docker stop took ${took} s."
[ "$(docker inspect -f '{{.State.ExitCode}}' openalgo-server)" = 0 ] || bad "The app did not exit cleanly on SIGTERM."

step "the app refuses to start without the proxy's secret"
sudo mv proxy-secret proxy-secret.kept
sudo install -m 0400 -o 1000 -g 1000 /dev/null proxy-secret
if timeout 120 docker compose run --rm --no-deps openalgo-server serve --data /data --http 0.0.0.0:5000 --ws 0.0.0.0:8765 \
    --trusted-proxy 172.30.0.1 --proxy-secret-file /run/secrets/proxy_secret > no-secret.txt 2>&1; then
    bad "The app started with an empty proxy secret."
fi
cat no-secret.txt
grep -q "proxy" no-secret.txt || bad "The refusal does not name the proxy's secret."
sudo rm -f proxy-secret
sudo mv proxy-secret.kept proxy-secret

step "down and up keep the data"
docker compose down
docker compose run --rm openalgo-server config --data /data show | tee show.txt
grep -q 'https://openalgo.ci.test' show.txt || bad "The setting did not survive docker compose down."
docker compose up -d
healthy || bad "The container did not become healthy again."

exit "$fail"
