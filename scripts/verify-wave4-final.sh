#!/usr/bin/env bash
# Final Wave 4 comprehensive visual & live-host verification script.
# Captures Retina PNGs, side-by-side Electron diffs, and H.264 .mp4 recordings under evidence/wave4-final/.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
VISUAL="$ROOT/scripts/visual-compare.sh"
OUT="$ROOT/evidence/wave4-final"
GPUI_DATA_DIR="$HOME/Library/Application Support/netcatty-gpui"

mkdir -p "$OUT/screenshots" "$OUT/videos" "$OUT/comparisons" "$OUT/logs"

# Reset ONLY the isolated netcatty-gpui experiment profile so Wave 4a first-run Test Lab hosts seed cleanly
rm -rf "$GPUI_DATA_DIR"

"$VISUAL" build >/dev/null
pf="$("$VISUAL" preflight)"
echo "[preflight] $pf"

# Launch freshly built Wave 4a binary
"$ROOT/target/debug/netcatty-gpui" >"$OUT/logs/gpui-runtime.log" 2>&1 &
GPID=$!
trap 'kill $GPID 2>/dev/null || true; wait $GPID 2>/dev/null || true' EXIT
for _ in $(seq 1 40); do
  if "$VISUAL" find --pid "$GPID" >/dev/null 2>&1; then
    break
  fi
  sleep 0.25
done
sleep 0.5

"$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60
osascript -e "tell application \"System Events\" to set frontmost of first process whose unix id is $GPID to true" || true
sleep 0.5

# 1. Main Window (Light) + Traffic-light AX + Corner Crop + Electron Light Comparison
"$VISUAL" ax-inspect --pid "$GPID" >"$OUT/logs/ax-main.json"
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/01-main-hosts-light.png"
"$VISUAL" crop "$OUT/screenshots/01-main-hosts-light.png" "$OUT/screenshots/01-main-corner-crop.png" 0 0 640 200
if [ -f "$ROOT/evidence/baseline/electron-vault-light-native.png" ]; then
  "$VISUAL" compare \
    "$ROOT/evidence/baseline/electron-vault-light-native.png" \
    "$OUT/screenshots/01-main-hosts-light.png" \
    "$OUT/comparisons/compare-main-light.png" \
    "Official Electron (Light)" "GPUI Wave 4a (Light)" \
    "$OUT/comparisons/diff-main-light.png"
fi

# 2. Settings Window + Application tab fix + Cmd+W close fix
"$VISUAL" key 43 --cmd # Cmd+,
sleep 1.0
"$VISUAL" ax-inspect --pid "$GPID" >"$OUT/logs/ax-settings-open.json"
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/01-settings-application.png"
"$VISUAL" crop "$OUT/screenshots/01-settings-application.png" "$OUT/screenshots/01-settings-tl-crop.png" 0 0 600 200
if [ -f "$ROOT/evidence/baseline/electron-settings-dark-native.png" ]; then
  "$VISUAL" compare \
    "$ROOT/evidence/baseline/electron-settings-dark-native.png" \
    "$OUT/screenshots/01-settings-application.png" \
    "$OUT/comparisons/compare-settings.png" \
    "Official Electron (Settings)" "GPUI Wave 4a (Settings)"
fi

# Test Fix #1: Cmd+W must close Settings window cleanly!
"$VISUAL" key 13 --cmd # Cmd+W
sleep 0.8
"$VISUAL" ax-inspect --pid "$GPID" >"$OUT/logs/ax-after-cmd-w.json"
python3 - "$OUT/logs/ax-after-cmd-w.json" <<'PY'
import json, sys
wins = json.load(open(sys.argv[1]))
titles = [w.get("title", "") for w in wins]
settings_left = [t for t in titles if "Settings" in t]
print("[CHECK Fix #1 Cmd+W Settings]", "PASS (closed cleanly)" if not settings_left else f"FAIL (still open: {titles})")
PY

# If Settings somehow remained open, close via red button so rest of sweep proceeds cleanly
python3 - "$OUT/logs/ax-after-cmd-w.json" "$VISUAL" <<'PY'
import json, subprocess, sys
wins = json.load(open(sys.argv[1]))
s = next((w for w in wins if "Settings" in w.get("title", "")), None)
if s:
    f = s["frame"]
    subprocess.run([sys.argv[2], "click", str(int(f["x"])+19), str(int(f["y"])+19)])
PY
sleep 0.3
"$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60
sleep 0.3

# 3. Vault Keychain (Fix #3), Notes (Fix #6), New Host Aside (Fix #5), Port Forwarding, Snippets
"$VISUAL" click 210 232 # Keychain
sleep 0.45
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-keychain.png"

"$VISUAL" click 210 316 # Port Forwarding
sleep 0.45
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-port-forwarding.png"

"$VISUAL" click 210 358 # Snippets
sleep 0.45
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-snippets.png"

"$VISUAL" click 210 400 # Notes
sleep 0.45
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-notes.png"

"$VISUAL" click 210 442 # Known Hosts
sleep 0.45
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-known-hosts.png"

"$VISUAL" click 210 484 # Logs
sleep 0.45
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-logs.png"

"$VISUAL" click 210 190 # Back to Hosts
sleep 0.4
"$VISUAL" click 1075 126 # + New Host aside
sleep 0.5
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02-vault-new-host-aside.png"
"$VISUAL" key 53 # Esc
sleep 0.3

# 4. SFTP Live Local Dual-Pane
"$VISUAL" click 325 82 # SFTP tab from Vaults
sleep 0.9
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/04-sftp-live-dual-pane.png"

# 5. Live Terminal Local PTY + Unified Single 32px Topbar (Fix #7) + Splits + Side Panel + Quick Switcher (Fix #8)
(
  sleep 0.5
  "$VISUAL" key 17 --cmd # Cmd+T -> real Local PTY
  sleep 1.2
  "$VISUAL" key 2 --cmd  # Cmd+D -> real side-by-side split PTY
  sleep 1.2
  # Click SidePanel toggle button (rightmost icon before close 'x' on 32px topbar: y=60+36+16=112)
  "$VISUAL" click $((120 + 1232)) $((60 + 52))
  sleep 1.2
) &
BG1=$!
"$VISUAL" record-rect 120 60 1280 800 5 "$OUT/videos/03-terminal-unified-splits-sidepanel.mp4"
wait "$BG1" || true
sleep 0.4
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/03-terminal-unified-splits-sidepanel.png"

# Quick Switcher (Fix #8 bottom padding)
"$VISUAL" key 38 --cmd # Cmd+J
sleep 0.6
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/08-quick-switcher-fixed.png"
"$VISUAL" key 53 # Esc
sleep 0.3

# 6. Return to Vaults (compact icon at 120+76+15=211, y=82) and test Live SSH, Telnet, VNC connections!
"$VISUAL" click 211 82
sleep 0.6

# Double-click OrbStack Test Lab (SSH 127.0.0.1:22222) at row 2 col 4 -> (1230, 452)
"$VISUAL" click 1230 452 --double
sleep 2.0
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/05-live-ssh-orbstack-lab.png"

# Return to Vaults -> Double-click Telnet Lab (127.0.0.1:22223) at row 3 col 1 -> (455, 538)
"$VISUAL" click 211 82
sleep 0.5
"$VISUAL" click 455 538 --double
sleep 1.5
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/06-live-telnet-lab.png"

# Return to Vaults -> Double-click VNC Desktop Lab (127.0.0.1:15900) at row 3 col 2 -> (715, 538)
"$VISUAL" click 211 82
sleep 0.5
(
  sleep 0.4
  "$VISUAL" click 715 538 --double
  sleep 2.8
) &
BG2=$!
"$VISUAL" record-rect 120 60 1280 800 4 "$OUT/videos/07-live-vnc-xfce-gpui.mp4"
wait "$BG2" || true
sleep 0.4
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/07-live-vnc-xfce-gpui.png"

# 7. Return to Vaults -> Open TopTabs Quick Controls popover & switch to Dark Mode!
"$VISUAL" click 211 82
sleep 0.5
# Quick Controls icon is 2nd from right in TopTabs (settings at 1374, quick controls ~ 1346, y=82)
"$VISUAL" click 1346 82
sleep 0.5
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/09-quick-controls-popover.png"
# Click "Dark" button inside Quick Controls popover (w-72 anchored top-right: Dark is right-most of Light/System/Dark segment)
"$VISUAL" click 1330 225
sleep 0.6
"$VISUAL" key 53 # Esc dismiss popover
sleep 0.4
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/09-main-hosts-dark.png"
if [ -f "$ROOT/evidence/baseline/electron-vault-dark-native.png" ]; then
  "$VISUAL" compare \
    "$ROOT/evidence/baseline/electron-vault-dark-native.png" \
    "$OUT/screenshots/09-main-hosts-dark.png" \
    "$OUT/comparisons/compare-main-dark.png" \
    "Official Electron (Dark)" "GPUI Wave 4a (Dark)" \
    "$OUT/comparisons/diff-main-dark.png"
fi

echo "=== CHECK GPUI RUNTIME LOGS FOR PANICS ==="
if grep -qi "panicked\|abort" "$OUT/logs/gpui-runtime.log"; then
  echo "[FAIL] Panic found in runtime log!"
  cat "$OUT/logs/gpui-runtime.log"
  exit 1
else
  echo "[PASS] Zero panics in gpui-runtime.log"
fi

kill $GPID 2>/dev/null || true
wait $GPID 2>/dev/null || true
trap - EXIT
echo "=== DONE WAVE 4 FINAL SWEEP ==="
ls -lh "$OUT/screenshots/" "$OUT/videos/" "$OUT/comparisons/"
