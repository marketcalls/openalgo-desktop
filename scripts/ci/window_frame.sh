#!/usr/bin/env bash
# A connector's page in the chat reaches nothing of the app: builds and runs
# src-tauri/examples/window_frame, a hostile page in a real window of this
# system, then the same window without the guard, which the frame has to notice
# wherever that leaves it a way to the app.
# On Linux it needs xvfb. Every exit code matters: the build's and each
# check's.
set -euo pipefail

cd "$(dirname "$0")/../../src-tauri"
cargo build --locked --example window_frame
folder="$(mktemp -d)"
mkdir "$folder/home" "$folder/view" "$folder/unguarded"

window() {
  local check=("${CARGO_TARGET_DIR:-target}/debug/examples/window_frame" "$@")
  if [ "$(uname)" = Linux ]; then
    check=(xvfb-run --auto-servernum "${check[@]}")
  fi
  if [ "${RUNNER_OS:-}" = Windows ]; then
    "${check[@]}"
  else
    HOME="$folder/home" XDG_CONFIG_HOME="$folder/home/.config" "${check[@]}"
  fi
}

window "$folder/view"
window "$folder/unguarded" unguarded
