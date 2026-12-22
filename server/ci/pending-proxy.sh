# shellcheck shell=bash
# Sourced by the CI smoke scripts. Until lane114/proxy (W5) is merged, the
# binary refuses --trusted-proxy, which the systemd unit and the compose
# file pass (their final form). PROXY_LANE_MERGED=false makes the smokes
# start the app without it; the integration lane sets it to true in
# server.yml, and this file then refuses to drop the flag.
#
# proxy_flag_supported <command that prints the binary's usage>
proxy_flag_supported() {
    # The whole usage text first, then the search: piping straight into
    # `grep -q` lets grep exit at the first match, and under pipefail the
    # writer's SIGPIPE (docker run on master's arm64 row) reads as "no flag".
    local usage
    usage=$("$@" --help 2>&1 || true)
    grep -q -- '--trusted-proxy' <<<"$usage"
}

# Exits with an error when the flag and the setting disagree; returns 0
# when the smoke must drop the flag (lane pending), 1 when it must not.
proxy_flag_pending() {
    local supported=0
    proxy_flag_supported "$@" && supported=1
    if [ "${PROXY_LANE_MERGED:-false}" = true ]; then
        [ "$supported" -eq 1 ] || { echo "::error::PROXY_LANE_MERGED is true but this binary has no --trusted-proxy."; exit 1; }
        return 1
    fi
    if [ "$supported" -eq 1 ]; then
        echo "::error::This binary has --trusted-proxy (lane114/proxy is in): set PROXY_LANE_MERGED to true in server.yml."
        exit 1
    fi
    echo "::warning::PENDING lane114/proxy: the app runs without --trusted-proxy in this smoke."
    return 0
}
