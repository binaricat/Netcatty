#!/usr/bin/env bash
# One-command Phase 0 native macOS screenshot, side-by-side compare, and .mp4 recorder.
# Requires macOS Screen Recording permission (System Settings -> Privacy & Security -> Screen & System Audio Recording).
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
VISUAL="$ROOT/scripts/visual-compare.sh"
OUT="$ROOT/evidence/phase0"
mkdir -p "$OUT"

if ! "$VISUAL" preflight >/dev/null 2>&1; then
  echo "[BLOCKED] Screen Recording permission not granted yet: $("$VISUAL" preflight || true)" >&2
  echo "Grant Screen Recording to Antigravity in System Settings -> Privacy & Security -> Screen & System Audio Recording." >&2
  exit 1
fi

# 1. Re-capture Electron baselines with native macOS traffic lights
node "$ROOT/scripts/capture-electron-baseline.mjs"

# 2. Launch netcatty-gpui and capture Main + Settings + 5s .mp4
"$ROOT/target/debug/netcatty-gpui" >/tmp/nc-gpui-p0-cap.log 2>&1 &
GPID=$!
trap 'kill $GPID 2>/dev/null || true' EXIT
sleep 1.8

"$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60
osascript -e "tell application \"System Events\" to set frontmost of first process whose unix id is $GPID to true" || true
sleep 0.5

"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/gpui-main-native.png"
"$VISUAL" crop "$OUT/gpui-main-native.png" "$OUT/gpui-main-traffic-lights-crop.png" 0 0 600 160

# Record 4s demo while opening Settings window
(
  sleep 1.2
  "$VISUAL" key 43 --cmd
) &
SUB_PID=$!
"$VISUAL" record-rect 120 60 1280 800 4 "$OUT/phase0-main-to-settings.mp4"
wait "$SUB_PID" || true

sleep 0.6
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/gpui-settings-native.png"
"$VISUAL" crop "$OUT/gpui-settings-native.png" "$OUT/gpui-settings-traffic-lights-crop.png" 0 0 600 200

# 3. Side-by-side comparisons vs official Electron native captures
if [ -f "$ROOT/evidence/baseline/electron-vault-dark-native.png" ]; then
  "$VISUAL" compare \
    "$ROOT/evidence/baseline/electron-vault-dark-native.png" \
    "$OUT/gpui-main-native.png" \
    "$OUT/compare-main-electron-vs-gpui.png" \
    "Official Electron (Main)" \
    "GPUI Phase 0 (Main)" \
    "$OUT/diff-main.png"
fi
if [ -f "$ROOT/evidence/baseline/electron-settings-dark-native.png" ]; then
  "$VISUAL" compare \
    "$ROOT/evidence/baseline/electron-settings-dark-native.png" \
    "$OUT/gpui-settings-native.png" \
    "$OUT/compare-settings-electron-vs-gpui.png" \
    "Official Electron (Settings)" \
    "GPUI Phase 0 (Settings)" \
    "$OUT/diff-settings.png"
fi

kill $GPID 2>/dev/null || true
wait $GPID 2>/dev/null || true
trap - EXIT
echo "[OK] Phase 0 native visual evidence saved under $OUT"
ls -lh "$OUT"
