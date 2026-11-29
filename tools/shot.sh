#!/usr/bin/env bash
# Runs the app in a headless sway and saves a PNG of it:
#   tools/shot.sh <out.png> [seconds] [VAR=value ...] [-- app arguments, a link]
# The app draws over Wayland with Mesa's lavapipe; grim captures the output (wlr-screencopy).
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
env DISPLAY= VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json "${envs[@]}" "$here/target/debug/duvet-desktop" "${args[@]}" > "$out.log" 2>&1 &
app=$!
sleep "$wait"
grim "$out" || echo "grim failed"
kill $app $sway_pid 2>/dev/null || true
wait 2>/dev/null || true
