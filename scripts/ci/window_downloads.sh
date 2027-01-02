#!/usr/bin/env bash
# A page's file reaches the Downloads folder: builds and runs
# src-tauri/examples/window_downloads.rs, a real web view, in a home folder of
# its own. macOS and Linux; on Linux it needs xvfb. Both exit codes matter:
# the build's and the check's.
set -euo pipefail

cd "$(dirname "$0")/../../src-tauri"
cargo build --locked --example window_downloads
home="$(mktemp -d)"
check=("${CARGO_TARGET_DIR:-target}/debug/examples/window_downloads" "$home")
if [ "$(uname)" = Linux ]; then
  check=(xvfb-run --auto-servernum "${check[@]}")
fi
HOME="$home" XDG_CONFIG_HOME="$home/.config" "${check[@]}"
