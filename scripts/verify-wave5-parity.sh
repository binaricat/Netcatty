#!/usr/bin/env bash
# Wave 5 Strict EVERY-PAGE Electron-vs-GPUI Visual Parity & Context-Menu/Browser Sweep.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
VISUAL="$ROOT/scripts/visual-compare.sh"
BASE="$ROOT/evidence/baseline-full"
OUT="$ROOT/evidence/wave5"
GPUI_DATA_DIR="$HOME/Library/Application Support/netcatty-gpui"

mkdir -p "$OUT/screenshots" "$OUT/comparisons" "$OUT/videos" "$OUT/logs"

# Clean isolated GPUI experiment data dir for deterministic first-run seeding
rm -rf "$GPUI_DATA_DIR"

"$VISUAL" build >/dev/null
echo "[preflight] $("$VISUAL" preflight)"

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

compare_page() {
  local idx="$1" name="$2" base_file="$3" gpui_file="$4"
  "$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/$gpui_file" >/dev/null
  "$VISUAL" compare \
    "$BASE/$base_file" \
    "$OUT/screenshots/$gpui_file" \
    "$OUT/comparisons/compare-${idx}-${name}.png" \
    "Official Electron ($name)" \
    "GPUI Wave 5 ($name)" \
    "$OUT/comparisons/diff-${idx}-${name}.png"
}

# 1-8. All 8 Vault Subpages (with video walkthrough + exact side-by-side comparisons)
(
  for y in 190 232 274 316 358 400 442 484; do
    "$VISUAL" click 210 "$y"
    sleep 0.55
  done
) &
BG_V=$!
"$VISUAL" record-rect 120 60 1280 800 5 "$OUT/videos/wave5-vault-all-8-pages.mp4"
wait "$BG_V" || true

"$VISUAL" click 210 190; sleep 0.4; compare_page "01" "vault-hosts" "electron-vault-hosts.png" "gpui-vault-hosts.png"
"$VISUAL" click 210 232; sleep 0.4; compare_page "02" "vault-keychain" "electron-vault-keychain.png" "gpui-vault-keychain.png"
"$VISUAL" click 210 274; sleep 0.4; compare_page "03" "vault-proxies" "electron-vault-proxies.png" "gpui-vault-proxies.png"
"$VISUAL" click 210 316; sleep 0.4; compare_page "04" "vault-port-forwarding" "electron-vault-port-forwarding.png" "gpui-vault-port-forwarding.png"
"$VISUAL" click 210 358; sleep 0.4; compare_page "05" "vault-snippets" "electron-vault-snippets.png" "gpui-vault-snippets.png"
"$VISUAL" click 210 400; sleep 0.4; compare_page "06" "vault-notes" "electron-vault-notes.png" "gpui-vault-notes.png"
"$VISUAL" click 210 442; sleep 0.4; compare_page "07" "vault-known-hosts" "electron-vault-known-hosts.png" "gpui-vault-known-hosts.png"
"$VISUAL" click 210 484; sleep 0.4; compare_page "08" "vault-logs" "electron-vault-logs.png" "gpui-vault-logs.png"

# 9. Dual-pane SFTP
"$VISUAL" click 325 82; sleep 0.8
compare_page "12" "sftp" "electron-sftp-view.png" "gpui-sftp-view.png"

# 10. Live Local Terminal -> Seamless 32px Topbar + HostTreeSidebar (NO trailing protocol tags)
"$VISUAL" key 17 --cmd # Cmd+T -> real Local PTY
sleep 1.4
compare_page "09" "terminal-view" "electron-terminal-view.png" "gpui-terminal-view.png"

# 11. Real Right-Click on Terminal Canvas -> Context Menu!
"$VISUAL" click 720 380 --right
sleep 0.5
compare_page "10" "terminal-context-menu" "electron-terminal-context-menu.png" "gpui-terminal-context-menu.png"
"$VISUAL" key 53 # Esc
sleep 0.3

# 12. Real Right-Click on Terminal Topbar (y = 60 + 36 + 16 = 112, x = 700) -> Customize Toolbar menu!
"$VISUAL" click 700 112 --right
sleep 0.5
"$VISUAL" snap --pid "$GPID" --index 0 --out "$OUT/screenshots/gpui-terminal-topbar-context-menu.png"
"$VISUAL" key 53 # Esc
sleep 0.3

# 13. Open Host Browser Side Panel (Globe button is 3rd from left in right toolbar: Highlight, SFTP, Browser)
# Click the Globe icon on the right side of the 32px topbar (~ x = 120 + 1280 - 155 = 1245, y = 112)
# Or open via canvas right-click -> "Open Browser"! Let's click Globe icon directly (let's verify exact pos: 8 icons * 28px = 224px from right edge -> 3rd icon is ~ 1400 - 160 = 1240)
(
  sleep 0.4
  "$VISUAL" click 720 380 --right
  sleep 0.9
  "$VISUAL" key 53
  sleep 0.4
  "$VISUAL" click 700 112 --right
  sleep 0.9
  "$VISUAL" key 53
  sleep 0.4
  # Click Globe button on 32px topbar (right edge is 120+1280=1400; 8 buttons of ~26px: Ellipsis, Zap, FileText, Search, Compose, Globe -> 6th from right ≈ 1400 - 155 = 1245)
  "$VISUAL" click 1245 112
  sleep 1.2
) &
BG_T=$!
"$VISUAL" record-rect 120 60 1280 800 5 "$OUT/videos/wave5-terminal-context-and-browser.mp4"
wait "$BG_T" || true
sleep 0.5
compare_page "11" "host-browser" "electron-terminal-host-browser.png" "gpui-terminal-host-browser.png"

echo "=== CHECK PANICS ==="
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
ls -lh "$OUT/comparisons/" "$OUT/videos/"
