#!/usr/bin/env bash
# A connector's page in the chat reaches nothing of the app: builds and runs
# src-tauri/examples/window_frame, a hostile page in a real window of this
# system. On Linux it needs xvfb. Both exit codes matter: the build's and the
# check's.
set -euo pipefail

cd "$(dirname "$0")/../../src-tauri"
cargo build --locked --example window_frame
folder="$(mktemp -d)"
mkdir "$folder/home" "$folder/view"
check=("${CARGO_TARGET_DIR:-target}/debug/examples/window_frame" "$folder/view")
if [ "$(uname)" = Linux ]; then
  check=(xvfb-run --auto-servernum "${check[@]}")
fi
if [ "${RUNNER_OS:-}" = Windows ]; then
  "${check[@]}"
else
  HOME="$folder/home" XDG_CONFIG_HOME="$folder/home/.config" "${check[@]}"
fi
