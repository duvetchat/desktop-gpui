#!/usr/bin/env bash
# Runs the app in a headless sway and saves a PNG of it:
#   [DUVET_BIN=<binary>] tools/shot.sh <out.png> [seconds] [VAR=value ...] [-- app arguments, a link]
# The app is target/debug/duvet-desktop, or the binary DUVET_BIN names (CI's build: tools/ci-build.sh).
# The app draws over Wayland with Mesa's lavapipe; grim captures the output (wlr-screencopy). The headless seat has
# no pointer of its own: SHOT_CLICKS clicks through a virtual one (tools/vpointer).
#   [SHOT_CLICKS="x,y …"] tools/shot.sh …
set -euo pipefail
out=$1; wait=${2:-8}; shift 2 || true
envs=(); args=()
while [ $# -gt 0 ]; do if [ "$1" = "--" ]; then shift; args=("$@"); break; fi; envs+=("$1"); shift; done
here=$(cd "$(dirname "$0")/.." && pwd)
run=$(mktemp -d); chmod 700 "$run"
export XDG_RUNTIME_DIR=$run XDG_DATA_HOME=${XDG_DATA_HOME:-$(mktemp -d)}
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
cat > "$run/config" <<CFG
output HEADLESS-1 resolution 1440x900 bg #202020 solid_color
default_border none
CFG
sway -c "$run/config" > "$run/sway.log" 2>&1 &
sway_pid=$!
for i in $(seq 100); do sock=$(ls "$run"/wayland-* 2>/dev/null | grep -v lock | head -1 || true); [ -n "$sock" ] && break; sleep 0.1; done
export WAYLAND_DISPLAY=$(basename "$sock")
# SHOT_CLICKS="x,y wait:ms move:x,y type:text key:name …": clicks and keys through a virtual pointer and keyboard
# (tools/vpointer). It starts before the app, so the app's window gets the seat's keyboard as it maps, and waits
# `seconds` before its first step.
clicker=
if [ -n "${SHOT_CLICKS:-}" ]; then
  [ -x "$here/tools/vpointer/target/release/vpointer" ] || (cd "$here/tools/vpointer" && cargo build --release -q)
  # shellcheck disable=SC2086
  "$here/tools/vpointer/target/release/vpointer" 1440 900 "wait:$((wait * 1000))" $SHOT_CLICKS &
  clicker=$!
  sleep 0.5
fi
env DISPLAY= VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json "${envs[@]}" "${DUVET_BIN:-$here/target/debug/duvet-desktop}" "${args[@]}" > "$out.log" 2>&1 &
app=$!
if [ -n "$clicker" ]; then
  wait "$clicker" || echo "vpointer failed"
else
  sleep "$wait"
fi
grim "$out" || echo "grim failed"
kill $app $sway_pid 2>/dev/null || true
wait 2>/dev/null || true
