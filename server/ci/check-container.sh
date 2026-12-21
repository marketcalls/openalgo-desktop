#!/usr/bin/env bash
# CI (server.yml, server-docker): the running container is confined as the
# reference compose file says, read from `docker inspect` and from the
# host's /proc/<pid>/status, since the image has no shell
# (docs/server-build.md, W10 and the checklist).
#
#   server/ci/check-container.sh <container>

set -euo pipefail
c="${1:?give the container}"
fail=0
bad() { echo "::error::$1"; fail=1; }
is() {
    local got
    got=$(docker inspect -f "$1" "$c")
    [ "$got" = "$2" ] || bad "${3}: ${got} (expected ${2})."
}

is '{{.Config.User}}' "1000:1000" "User"
is '{{.HostConfig.ReadonlyRootfs}}' "true" "Read-only root"
is '{{.HostConfig.Privileged}}' "false" "Privileged"
is '{{json .HostConfig.CapDrop}}' '["ALL"]' "Dropped capabilities"
is '{{json .HostConfig.CapAdd}}' 'null' "Added capabilities"
is '{{json .HostConfig.SecurityOpt}}' '["no-new-privileges:true"]' "Security options"
is '{{.HostConfig.Init}}' "true" "Init"
is '{{.HostConfig.PidsLimit}}' "512" "Process limit"
is '{{.HostConfig.Memory}}' "2147483648" "Memory limit"
is '{{.HostConfig.NanoCpus}}' "2000000000" "CPU limit"
is '{{range .HostConfig.Ulimits}}{{.Name}}={{.Soft}}:{{.Hard}}{{end}}' "nofile=65536:65536" "Open-file limit"
is '{{.HostConfig.LogConfig.Type}} {{index .HostConfig.LogConfig.Config "max-size"}} {{index .HostConfig.LogConfig.Config "max-file"}}' \
    "json-file 10m 5" "Log rotation"
is '{{.HostConfig.RestartPolicy.Name}}' "unless-stopped" "Restart policy"
is '{{.Config.StopSignal}}' "SIGTERM" "Stop signal"
is '{{json .HostConfig.Tmpfs}}' '{"/tmp":"size=64m,mode=1777,noexec,nosuid,nodev"}' "tmpfs"
# Published on loopback only.
bindings=$(docker inspect -f '{{range $p, $b := .HostConfig.PortBindings}}{{range $b}}{{.HostIp}} {{end}}{{end}}' "$c")
for ip in $bindings; do
    [ "$ip" = "127.0.0.1" ] || bad "A port is published on ${ip}, not 127.0.0.1."
done
[ -n "$bindings" ] || bad "No port is published."
# Only the data volume and the proxy's secret are mounted, never the
# Docker socket; the secret is a file the image's user alone may read.
mounts=$(docker inspect -f '{{range .Mounts}}{{.Type}}:{{.Destination}}{{"\n"}}{{end}}' "$c" | sed '/^$/d' | sort | tr '\n' ' ')
[ "$mounts" = "bind:/run/secrets/proxy_secret volume:/data " ] \
    || bad "Mounts: ${mounts} (expected the data volume and the proxy's secret)."
secret=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/run/secrets/proxy_secret"}}{{.Source}}{{end}}{{end}}' "$c")
[ -n "$secret" ] && [ "$(sudo stat -c '%a %u:%g' "$secret")" = "400 1000:1000" ] \
    || bad "The proxy's secret on the host is $(sudo stat -c '%a %u:%g' "$secret" 2>/dev/null || echo missing), not 400 1000:1000."
docker inspect -f '{{range .Mounts}}{{if eq .Destination "/run/secrets/proxy_secret"}}{{.RW}}{{end}}{{end}}' "$c" | grep -qx false \
    || bad "The proxy's secret is mounted writable."
docker inspect -f '{{range .Mounts}}{{.Source}}{{end}}' "$c" | grep -q docker.sock && bad "The Docker socket is mounted."

# The app process itself, as the kernel sees it.
pid=$(docker inspect -f '{{.State.Pid}}' "$c")
app=$(pgrep -P "$pid" -x openalgo-server || true)
[ -n "$app" ] || app="$pid"
status=$(sudo cat "/proc/${app}/status")
echo "$status" | grep -E '^(Name|Uid|Gid|CapEff|CapPrm|CapBnd|NoNewPrivs|Seccomp):'
echo "$status" | grep -qE '^Uid:\s+1000\s+1000\s+1000\s+1000$' || bad "The app does not run as UID 1000."
echo "$status" | grep -qE '^Gid:\s+1000\s+1000\s+1000\s+1000$' || bad "The app does not run as GID 1000."
echo "$status" | grep -qE '^CapEff:\s+0+$' || bad "The app has effective capabilities."
echo "$status" | grep -qE '^CapPrm:\s+0+$' || bad "The app has permitted capabilities."
echo "$status" | grep -qE '^NoNewPrivs:\s+1$' || bad "NoNewPrivs is not set."
echo "$status" | grep -qE '^Seccomp:\s+2$' || bad "Docker's seccomp filter is not on."

# The data volume on the host: owner-only for 1000:1000.
volume=$(docker inspect -f '{{range .Mounts}}{{.Name}}{{end}}' "$c")
mode=$(sudo stat -c '%a %u:%g' "$(docker volume inspect -f '{{.Mountpoint}}' "$volume")")
[ "$mode" = "700 1000:1000" ] || bad "The data volume is ${mode}, not 700 1000:1000."

exit "$fail"
