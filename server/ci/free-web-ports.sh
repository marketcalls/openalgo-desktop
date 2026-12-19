#!/usr/bin/env bash
# CI only: GitHub's Ubuntu runners come with a program already listening on
# port 80 or 443, which a real server would not have; install.sh refuses
# to set up nginx beside it (check_web_ports). This stops each such
# program's systemd unit (or the process) and says what it was. Run as root.
set -euo pipefail

for port in 80 443; do
    { ss -H -ltnp "( sport = :${port} )" | grep -o 'pid=[0-9]*' || true; } | cut -d= -f2 | sort -u | while read -r pid; do
        name=$(ps -o comm= -p "$pid" || true)
        [ "$name" != nginx ] || continue
        unit=$(ps -o unit= -p "$pid" | tr -d ' ' || true)
        echo "Port ${port}: ${name:-?} (pid ${pid}, unit ${unit:-none}); stopping it for this test."
        case "$unit" in
            *.service) systemctl stop "$unit" || kill "$pid" || true ;;
            *) kill "$pid" || true ;;
        esac
    done
done
sleep 1
ss -ltn '( sport = :80 or sport = :443 )'
