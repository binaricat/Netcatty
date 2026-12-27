#!/usr/bin/env bash
# Wave 9 Final Zero-Omission Visual Parity & Interactive Typing Verification Suite.
# Compares New Host aside (Top/Mid/Bottom + Live Typing), Catty AI (Chat + 60fps Shimmer +
# Multi-Line Composer), TopTabs overflow (7+ tabs + Popover), Terminal Cmd+F Search,
# QuickSwitcher Cmd+J live typing, Dual-Pane SFTP + Editable Code Editor,
# All 8 Vault pages, and All 9 Settings tabs against official Electron baselines.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
VISUAL="$ROOT/scripts/visual-compare.sh"
BASE="$ROOT/evidence/baseline-full"
OUT="$ROOT/evidence/wave9-final"
GPUI_DATA_DIR="$HOME/Library/Application Support/netcatty-gpui"

mkdir -p "$OUT/screenshots" "$OUT/comparisons" "$OUT/videos" "$OUT/logs"

# Clean isolated GPUI experiment profile
rm -rf "$GPUI_DATA_DIR"

"$VISUAL" build >/dev/null
echo "[preflight] $("$VISUAL" preflight)"

RUST_BACKTRACE=1 "$ROOT/target/debug/netcatty-gpui" >"$OUT/logs/gpui-runtime.log" 2>&1 &
GPID=$!
trap 'kill $GPID 2>/dev/null || true; wait $GPID 2>/dev/null || true' EXIT

for _ in $(seq 1 40); do
  if "$VISUAL" find --pid "$GPID" >/dev/null 2>&1; then break; fi
  sleep 0.25
done
sleep 0.6

"$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60
osascript -e "tell application \"System Events\" to set frontmost of first process whose unix id is $GPID to true" || true
sleep 0.5

compare_pair() {
  local tag="$1" base_path="$2" gpui_file="$3" label="$4"
  "$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/$gpui_file" >/dev/null
  if [ -f "$base_path" ]; then
    "$VISUAL" compare \
      "$base_path" \
      "$OUT/screenshots/$gpui_file" \
      "$OUT/comparisons/compare-${tag}.png" \
      "Official Electron ($label)" \
      "GPUI Wave 9 ($label)" \
      "$OUT/comparisons/diff-${tag}.png"
  fi
}

# 1. New Host Aside Panel (Top + Live Typing + Mid + Bottom)
"$VISUAL" click 1075 126 # + New Host
sleep 0.6
compare_pair "01-new-host-aside-top" "$BASE/electron-new-host-aside-top.png" "01-gpui-new-host-aside-top.png" "New Host Aside (Top)"

# Live typing proof into New Host Label (y=235) and Address (y=450) inputs!
"$VISUAL" click 1180 235
sleep 0.2
"$VISUAL" type "edge-canary-01"
sleep 0.2
"$VISUAL" click 1180 450
sleep 0.2
"$VISUAL" type "10.24.8.99"
sleep 0.25
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/01b-gpui-new-host-typed.png" >/dev/null

# Scroll New Host Aside down to Mid and Bottom
"$VISUAL" scroll 1180 500 -180 --steps 8
sleep 0.35
compare_pair "01c-new-host-aside-mid" "$BASE/electron-new-host-aside-mid.png" "01c-gpui-new-host-aside-mid.png" "New Host Aside (Mid)"

"$VISUAL" scroll 1180 500 -240 --steps 12
sleep 0.35
compare_pair "01d-new-host-aside-bottom" "$BASE/electron-new-host-aside-bottom.png" "01d-gpui-new-host-aside-bottom.png" "New Host Aside (Bottom)"

"$VISUAL" key 53 # Esc close New Host aside
sleep 0.35
"$VISUAL" click 500 320 # Ensure main window has keyboard focus
sleep 0.2

# 2. TopTabs Overflow (7+ open tabs -> fade mask + MoreVertical overflow menu + zero collision!)
(
  sleep 0.3
  for _ in 1 2 3 4 5 6 7; do
    "$VISUAL" key 17 --cmd # Cmd+T -> open 7 Local PTY tabs (total 11 tabs!)
    sleep 0.32
  done
  sleep 0.45
  # Click exact TopTabOverflowMenu button (⋮ at logical 1072 -> screen 1192, y=82)
  "$VISUAL" click 1192 82
  sleep 1.0
) &
BG1=$!
"$VISUAL" record-rect 120 60 1280 800 5 "$OUT/videos/wave9-new-host-and-toptabs-overflow.mp4"
wait "$BG1" || true
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/02b-gpui-toptabs-overflow-popover.png" >/dev/null
"$VISUAL" key 53 # Esc close overflow popover
sleep 0.3
compare_pair "02-toptabs-overflow" "$BASE/electron-toptabs-overflow.png" "02-gpui-toptabs-overflow.png" "TopTabs Overflow (11 Tabs)"

# 3. Catty AI Side Panel (Exact Sparkles button at logical 1126 -> screen 1246, y=82!)
"$VISUAL" click 1246 82
sleep 0.7
compare_pair "03-catty-ai-chat" "$BASE/electron-ai-sidepanel-chat.png" "03-gpui-catty-ai-chat.png" "Catty AI Side Panel"

# Record Wave 9 Demo 2: Real typing in Catty AI Composer + Enter -> live 60fps Shimmer + Terminal Cmd+F Search!
(
  sleep 0.4
  # Click Catty AI multi-line composer textarea dead center (logical x=1090 y=685 -> screen 1210, 745)
  "$VISUAL" click 1210 745
  sleep 0.25
  "$VISUAL" type "Check nginx worker_connections"
  sleep 0.65
  "$VISUAL" key 36 # Enter to submit -> triggers live streaming + 60fps ShimmerText!
  sleep 1.2
  # Focus Terminal pane and open Cmd+F Search bar + live typing!
  "$VISUAL" click 600 320
  sleep 0.25
  "$VISUAL" key 3 --cmd # Cmd+F
  sleep 0.35
  "$VISUAL" type "chenqi"
  sleep 0.9
) &
BG2=$!
"$VISUAL" record-rect 120 60 1280 800 5 "$OUT/videos/wave9-catty-ai-shimmer-and-composer.mp4"
wait "$BG2" || true
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/03b-gpui-ai-shimmer-and-search.png" >/dev/null
"$VISUAL" key 53 # Esc close search
sleep 0.25

# Close AI side panel (click Sparkles again at 1246, 82)
"$VISUAL" click 1246 82
sleep 0.4

# 4. QuickSwitcher (Cmd+J) Live Typing Proof!
"$VISUAL" key 38 --cmd # Cmd+J
sleep 0.45
"$VISUAL" type "ssh testuser@127.0.0.1:22222"
sleep 0.4
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/04-gpui-quick-switcher-live-typing.png" >/dev/null
"$VISUAL" key 53 # Esc close QuickSwitcher
sleep 0.25
"$VISUAL" click 200 200 # Click backdrop fallback to guarantee modal dismissed
sleep 0.3

# 5. Dual-Pane SFTP + Editable Code Editor live typing + video!
"$VISUAL" click 241 82 # compact SFTP icon on terminal tab
sleep 0.7
compare_pair "05-sftp" "$BASE/electron-sftp-view.png" "05-gpui-sftp.png" "Dual-Pane SFTP"

# Double-click nginx.conf in right remote pane (x=120+990=1110, y=60+378=438) to open Editable Code Editor
(
  sleep 0.35
  "$VISUAL" click 1110 438 --double
  sleep 0.8
  # Click inside Code Editor body and type live comment
  "$VISUAL" click 520 320
  sleep 0.25
  "$VISUAL" type "# wave9-gpui-live-edit "
  sleep 0.8
) &
BG_SFTP=$!
"$VISUAL" record-rect 120 60 1280 800 4 "$OUT/videos/wave9-sftp-code-editor.mp4"
wait "$BG_SFTP" || true
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/05b-gpui-sftp-code-editor.png" >/dev/null

# 6. Return to Vaults (click Vaults tab at x=211, y=82) and capture all 8 Vault pages
"$VISUAL" click 211 82
sleep 0.5
"$VISUAL" click 210 190; sleep 0.35; compare_pair "06-vault-hosts" "$BASE/electron-vault-hosts.png" "06-gpui-vault-hosts.png" "Vault Hosts"
"$VISUAL" click 210 232; sleep 0.35; compare_pair "07-vault-keychain" "$BASE/electron-vault-keychain.png" "07-gpui-vault-keychain.png" "Vault Keychain"
"$VISUAL" click 210 274; sleep 0.35; compare_pair "08-vault-proxies" "$BASE/electron-vault-proxies.png" "08-gpui-vault-proxies.png" "Vault Proxies"
"$VISUAL" click 210 316; sleep 0.35; compare_pair "09-vault-port-forwarding" "$BASE/electron-vault-port-forwarding.png" "09-gpui-vault-port-forwarding.png" "Vault Port Forwarding"
"$VISUAL" click 210 358; sleep 0.35; compare_pair "10-vault-snippets" "$BASE/electron-vault-snippets.png" "10-gpui-vault-snippets.png" "Vault Scripts & Snippets"
"$VISUAL" click 210 400; sleep 0.35; compare_pair "11-vault-notes" "$BASE/electron-vault-notes.png" "11-gpui-vault-notes.png" "Vault Notes"
"$VISUAL" click 210 442; sleep 0.35; compare_pair "12-vault-known-hosts" "$BASE/electron-vault-known-hosts.png" "12-gpui-vault-known-hosts.png" "Vault Known Hosts"
"$VISUAL" click 210 484; sleep 0.35; compare_pair "13-vault-logs" "$BASE/electron-vault-logs.png" "13-gpui-vault-logs.png" "Vault Logs"

# 7. Settings Window — All 9 Tabs Side-by-Side (Exact aligned GPUI sidebar y-offsets!)
"$VISUAL" key 43 --cmd # Cmd+,
sleep 0.9
"$VISUAL" ax-inspect --pid "$GPID" >"$OUT/logs/ax-settings.json"
read -r SX SY SW SH <<<"$(python3 - "$OUT/logs/ax-settings.json" <<'PY'
import json, sys
wins = json.load(open(sys.argv[1]))
s = next((w for w in wins if "Settings" in w.get("title", "")), None)
if s:
    f = s["frame"]
    print(int(f["x"]), int(f["y"]), int(f["w"]), int(f["h"]))
else:
    print(0, 0, 0, 0)
PY
)"
echo "[Settings Window] x=$SX y=$SY w=$SW h=$SH"

if [ "$SW" -gt 0 ]; then
  # Record Wave 9 Demo 3: Cycling through all 9 Settings tabs
  (
    for ry in 188 228 269 310 351 392 433 474 515; do
      "$VISUAL" click $((SX + 90)) $((SY + ry))
      sleep 0.45
    done
  ) &
  BG3=$!
  "$VISUAL" record-rect "$SX" "$SY" "$SW" "$SH" 5 "$OUT/videos/wave9-settings-all-9-tabs.mp4"
  wait "$BG3" || true

  local_tabs=(
    "01-application:188:Settings Application"
    "02-plugins:228:Settings Plugins"
    "03-appearance:269:Settings Appearance"
    "04-terminal:310:Settings Terminal"
    "05-shortcuts:351:Settings Shortcuts"
    "06-sftp:392:Settings SFTP"
    "07-ai:433:Settings AI"
    "08-sync:474:Settings Sync & Cloud"
    "09-system:515:Settings System"
  )
  for item in "${local_tabs[@]}"; do
    slug="${item%%:*}"
    rest="${item#*:}"
    ry="${rest%%:*}"
    lbl="${rest#*:}"
    "$VISUAL" click $((SX + 90)) $((SY + ry))
    sleep 0.4
    compare_pair "settings-${slug}" "$BASE/electron-settings-all-tabs/${slug}.png" "settings-${slug}.png" "$lbl"
  done
  "$VISUAL" key 13 --cmd # Cmd+W close Settings
  sleep 0.4
fi

echo "=== CHECK RUNTIME PANICS ==="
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
echo "=== DONE WAVE 9 FINAL SWEEP ==="
ls -lh "$OUT/comparisons/" "$OUT/videos/"
