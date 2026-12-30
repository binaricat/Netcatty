#!/usr/bin/env bash
# Master verification & screen-recording suite for Netcatty GPUI (Wave 4+).
#
# Tests and records screenshots (PNG) + screen recordings (.mp4) + Electron side-by-side
# comparisons across ALL Netcatty subsystems against the isolated local test lab.
#
# Usage:
#   ./scripts/verify-all-subsystems.sh [--suite all|preflight|chrome|vault|terminal|sftp|portforward|telnet|sidepanel|rdp-vnc|settings|overlays] [--out <dir>] [--skip-build]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VISUAL="$ROOT/scripts/visual-compare.sh"
LAB_DIR="$ROOT/evidence/test-lab"
OUT_DIR="$ROOT/evidence/wave4"
SUITE="all"
SKIP_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --suite) SUITE="$2"; shift 2 ;;
    --out) OUT_DIR="$2"; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    -h|--help)
      sed -n '2,10p' "$0"
      exit 0
      ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

mkdir -p "$OUT_DIR/screenshots" "$OUT_DIR/videos" "$OUT_DIR/comparisons" "$OUT_DIR/logs"
REPORT_MD="$OUT_DIR/REPORT.md"
RESULTS_TSV="$OUT_DIR/results.tsv"
: > "$RESULTS_TSV"

SCREEN_OK=0
AX_OK=0
GPID=""

record_result() {
  local suite="$1" check="$2" status="$3" artifact="$4" notes="$5"
  printf "%s\t%s\t%s\t%s\t%s\n" "$suite" "$check" "$status" "$artifact" "$notes" >> "$RESULTS_TSV"
  printf "[%-7s] %-14s %-34s %s %s\n" "$status" "$suite" "$check" "$artifact" "$notes"
}

cleanup() {
  if [ -n "${GPID:-}" ]; then
    kill "$GPID" 2>/dev/null || true
    wait "$GPID" 2>/dev/null || true
    GPID=""
  fi
}
trap cleanup EXIT

check_preflight() {
  "$VISUAL" build >/dev/null
  local pf
  pf="$("$VISUAL" preflight || true)"
  echo "[preflight] $pf"
  if echo "$pf" | grep -q '"screenCapture":true'; then SCREEN_OK=1; fi
  if echo "$pf" | grep -q '"accessibility":true'; then AX_OK=1; fi

  if [ "$AX_OK" -eq 1 ]; then
    record_result "preflight" "macos-accessibility" "PASS" "-" "AXIsProcessTrusted=true"
  else
    record_result "preflight" "macos-accessibility" "FAIL" "-" "Grant Accessibility to Antigravity"
  fi

  if [ "$SCREEN_OK" -eq 1 ]; then
    record_result "preflight" "macos-screen-recording" "PASS" "-" "CGPreflightScreenCaptureAccess=true"
  else
    record_result "preflight" "macos-screen-recording" "BLOCKED" "-" "Enable Screen Recording for Antigravity in System Settings"
  fi
}

check_test_lab() {
  # 1. SSH + SFTP + tmux + internal HTTP echo via -L
  if ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes -o ConnectTimeout=4 \
      -i "$LAB_DIR/id_ed25519" -p 22222 testuser@127.0.0.1 'tmux has-session -t demo-session && ls ~/sftp-fixtures/测试文件.txt >/dev/null' 2>/dev/null; then
    record_result "lab" "ssh-sftp-tmux-target" "PASS" "127.0.0.1:22222" "netcatty-gpui-test-host healthy"
  else
    record_result "lab" "ssh-sftp-tmux-target" "FAIL" "127.0.0.1:22222" "Run scripts/test-lab/setup.sh"
  fi

  # 2. Telnet stub
  if python3 - <<'PY' >/dev/null 2>&1
import socket
s = socket.create_connection(("127.0.0.1", 22223), timeout=3)
s.recv(1024)
s.sendall(b"uname\r\n")
r = s.recv(1024).decode()
s.sendall(b"quit\r\n")
s.close()
assert "netcatty-gpui-test-host" in r
PY
  then
    record_result "lab" "telnet-target" "PASS" "127.0.0.1:22223" "Telnet stub responsive"
  else
    record_result "lab" "telnet-target" "FAIL" "127.0.0.1:22223" "Telnet stub unreachable"
  fi

  # 3. VNC RFB target
  if python3 - <<'PY' >/dev/null 2>&1
import socket
s = socket.create_connection(("127.0.0.1", 15900), timeout=3)
b = s.recv(32)
s.close()
assert b.startswith(b"RFB 003.008")
PY
  then
    record_result "lab" "vnc-rfb-target" "PASS" "127.0.0.1:15900" "netcatty-vnc-test RFB 003.008 live"
  else
    record_result "lab" "vnc-rfb-target" "WARN" "127.0.0.1:15900" "netcatty-vnc-test not listening"
  fi

  # 4. UTM Win11 RDP target (informational; do not auto-start)
  local utm_st
  utm_st="$(utmctl status 35E9AB38-A0C1-4EE6-99C9-05C22461914F 2>/dev/null || echo unavailable)"
  record_result "lab" "utm-rdp-vm" "INFO" "35E9AB38-A0C1-4EE6-99C9-05C22461914F" "status=$utm_st"
}

run_cargo_build_and_tests() {
  if [ "$SKIP_BUILD" -eq 1 ]; then
    record_result "build" "cargo-workspace" "SKIP" "-" "--skip-build specified"
    return
  fi
  (
    cd "$ROOT"
    if cargo +1.100.1 test --workspace >"$OUT_DIR/logs/cargo-test.log" 2>&1; then
      local summary
      summary="$(grep -E 'test result:' "$OUT_DIR/logs/cargo-test.log" | tr '\n' '; ' | sed 's/; $//')"
      record_result "build" "cargo-test-workspace" "PASS" "$OUT_DIR/logs/cargo-test.log" "$summary"
    else
      record_result "build" "cargo-test-workspace" "FAIL" "$OUT_DIR/logs/cargo-test.log" "See log"
      return 1
    fi
    if cargo +1.100.1 build --bin netcatty-gpui >"$OUT_DIR/logs/cargo-build.log" 2>&1; then
      record_result "build" "cargo-build-app" "PASS" "target/debug/netcatty-gpui" "Built cleanly"
    else
      record_result "build" "cargo-build-app" "FAIL" "$OUT_DIR/logs/cargo-build.log" "See log"
      return 1
    fi
  )
}

launch_gpui() {
  cleanup
  "$ROOT/target/debug/netcatty-gpui" >"$OUT_DIR/logs/gpui-runtime.log" 2>&1 &
  GPID=$!
  sleep 2.0
  if ! ps -p "$GPID" >/dev/null 2>&1; then
    record_result "runtime" "gpui-launch" "FAIL" "$OUT_DIR/logs/gpui-runtime.log" "Process exited early"
    return 1
  fi
  if [ "$AX_OK" -eq 1 ]; then
    "$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60 >/dev/null 2>&1 || true
    osascript -e "tell application \"System Events\" to set frontmost of first process whose unix id is $GPID to true" >/dev/null 2>&1 || true
    sleep 0.4
  fi
  record_result "runtime" "gpui-launch" "PASS" "pid=$GPID" "1280x800 at (120,60)"
}

snap_if_allowed() {
  local suite="$1" name="$2" win_idx="${3:-0}"
  local out="$OUT_DIR/screenshots/${name}.png"
  if [ "$SCREEN_OK" -ne 1 ]; then
    record_result "$suite" "screenshot:$name" "BLOCKED" "$out" "Needs Screen Recording permission"
    return 0
  fi
  if "$VISUAL" snap --pid "$GPID" --index "$win_idx" --out "$out" >/dev/null 2>&1; then
    record_result "$suite" "screenshot:$name" "PASS" "$out" "Captured Retina PNG"
  else
    record_result "$suite" "screenshot:$name" "FAIL" "$out" "screencapture failed"
  fi
}

record_clip_if_allowed() {
  local suite="$1" name="$2" dur="$3"
  local out="$OUT_DIR/videos/${name}.mp4"
  if [ "$SCREEN_OK" -ne 1 ]; then
    record_result "$suite" "video:$name" "BLOCKED" "$out" "Needs Screen Recording permission"
    return 0
  fi
  if "$VISUAL" record-rect 120 60 1280 800 "$dur" "$out" >/dev/null 2>&1; then
    record_result "$suite" "video:$name" "PASS" "$out" "${dur}s H.264 mp4"
  else
    record_result "$suite" "video:$name" "FAIL" "$out" "Recording failed"
  fi
}

verify_chrome_traffic_lights() {
  if [ "$AX_OK" -eq 1 ]; then
    "$VISUAL" ax-inspect --pid "$GPID" >"$OUT_DIR/logs/ax-main.json"
    if python3 - "$OUT_DIR/logs/ax-main.json" <<'PY'
import json, sys
wins = json.load(open(sys.argv[1]))
assert len(wins) >= 1
tl = wins[0]["trafficLights"]
assert tl["close"]["relX"] == 11 and tl["close"]["relY"] == 11
assert tl["fullscreen"]["rightEdge"] == 73 and tl["fullscreen"]["bottomEdge"] == 27
PY
    then
      record_result "chrome" "main-traffic-lights-ax" "PASS" "$OUT_DIR/logs/ax-main.json" "close=(11,11) R=73 B=27 (0px delta)"
    else
      record_result "chrome" "main-traffic-lights-ax" "FAIL" "$OUT_DIR/logs/ax-main.json" "Traffic light coords drifted"
    fi
  fi

  snap_if_allowed "chrome" "01-main-vault-windowed" 0
  if [ "$SCREEN_OK" -eq 1 ] && [ -f "$OUT_DIR/screenshots/01-main-vault-windowed.png" ]; then
    "$VISUAL" crop "$OUT_DIR/screenshots/01-main-vault-windowed.png" "$OUT_DIR/screenshots/01-main-traffic-lights-crop.png" 0 0 600 160 >/dev/null
    if [ -f "$ROOT/evidence/baseline/electron-vault-dark-native.png" ]; then
      "$VISUAL" compare \
        "$ROOT/evidence/baseline/electron-vault-dark-native.png" \
        "$OUT_DIR/screenshots/01-main-vault-windowed.png" \
        "$OUT_DIR/comparisons/01-main-electron-vs-gpui.png" \
        "Official Electron (Main)" "GPUI Rewrite (Main)" \
        "$OUT_DIR/comparisons/01-main-diff.png" >/dev/null
      record_result "chrome" "compare-main-vs-electron" "PASS" "$OUT_DIR/comparisons/01-main-electron-vs-gpui.png" "Side-by-side + diff"
    fi
  fi

  # Open Settings window via Cmd+, (keycode 43) with fallback click on sidebar Settings
  "$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60 >/dev/null 2>&1 || true
  sleep 0.25
  "$VISUAL" key 43 --cmd
  sleep 1.0
  if [ "$AX_OK" -eq 1 ]; then
    "$VISUAL" ax-inspect --pid "$GPID" >"$OUT_DIR/logs/ax-both.json"
    if python3 - "$OUT_DIR/logs/ax-both.json" <<'PY'
import json, sys
wins = json.load(open(sys.argv[1]))
settings = [w for w in wins if "Settings" in w.get("title", "")]
assert len(settings) == 1, f"Settings window not found: {[w.get('title') for w in wins]}"
tl = settings[0]["trafficLights"]
assert tl["close"]["relX"] == 11 and tl["close"]["relY"] == 11
assert tl["zoom"]["rightEdge"] == 73 and tl["zoom"]["bottomEdge"] == 27
PY
    then
      record_result "chrome" "settings-traffic-lights-ax" "PASS" "$OUT_DIR/logs/ax-both.json" "Settings close=(11,11) R=73 B=27 (0px delta)"
    else
      record_result "chrome" "settings-traffic-lights-ax" "FAIL" "$OUT_DIR/logs/ax-both.json" "Settings window/traffic lights check failed"
    fi
  fi
  snap_if_allowed "chrome" "01-settings-window" 0
  # Capture Settings tabs (Appearance, Terminal 198 themes, Shortcuts, Sync & Cloud, System) before closing
  if [ "$AX_OK" -eq 1 ] && [ -f "$OUT_DIR/logs/ax-both.json" ]; then
    read -r sx sy sw sh <<<"$(python3 - "$OUT_DIR/logs/ax-both.json" <<'PY'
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
    if [ "$sw" -gt 0 ]; then
      # Click Settings sidebar tabs (left sidebar x=sx+90, items ~ y=sy+160..460 every ~38px)
      "$VISUAL" click $((sx + 90)) $((sy + 215)) # Appearance
      sleep 0.35
      snap_if_allowed "settings" "08-settings-appearance" 0
      "$VISUAL" click $((sx + 90)) $((sy + 253)) # Terminal
      sleep 0.35
      snap_if_allowed "settings" "08-settings-terminal" 0
      "$VISUAL" click $((sx + 90)) $((sy + 291)) # Shortcuts
      sleep 0.35
      snap_if_allowed "settings" "08-settings-shortcuts" 0
      "$VISUAL" click $((sx + 90)) $((sy + 405)) # Sync & Cloud
      sleep 0.35
      snap_if_allowed "settings" "08-settings-sync" 0
      # Close Settings window via its red macOS traffic-light button (relX=11+8=19, relY=11+8=19)
      "$VISUAL" click $((sx + 19)) $((sy + 19))
      sleep 0.5
    fi
  fi
  # Re-focus Main Window cleanly
  "$VISUAL" resize --pid "$GPID" --width 1280 --height 800 --x 120 --y 60 >/dev/null 2>&1 || true
  sleep 0.3
}

verify_vault_pages() {
  # Vault left sidebar items (x=120+90=210; y offsets for Hosts..Logs at 1280x800)
  local -a pages=(
    "02-vault-hosts:190"
    "02-vault-keychain:232"
    "02-vault-proxies:274"
    "02-vault-port-forwarding:316"
    "02-vault-snippets:358"
    "02-vault-notes:400"
    "02-vault-known-hosts:442"
    "02-vault-logs:484"
  )
  if [ "$SCREEN_OK" -eq 1 ]; then
    (
      for item in "${pages[@]}"; do
        y="${item#*:}"
        "$VISUAL" click 210 "$y"
        sleep 0.55
      done
    ) &
    local bg_pid=$!
    record_clip_if_allowed "vault" "02-vault-all-8-pages" 5
    wait "$bg_pid" || true
  fi
  for item in "${pages[@]}"; do
    name="${item%%:*}"
    y="${item#*:}"
    "$VISUAL" click 210 "$y"
    sleep 0.35
    snap_if_allowed "vault" "$name" 0
  done
  # Return to Hosts and open + New Host aside panel to inspect HostDetailsPanel & HostIconPicker
  "$VISUAL" click 210 190
  sleep 0.35
  "$VISUAL" click 1075 126
  sleep 0.5
  snap_if_allowed "vault" "02-vault-new-host-aside" 0
  "$VISUAL" key 53 # Escape to close aside
  sleep 0.3
}

verify_terminal_and_overlays() {
  # Local shell via Cmd+T (keycode 17)
  "$VISUAL" key 17 --cmd
  sleep 1.0
  snap_if_allowed "terminal" "03-terminal-local-pty" 0

  # Split pane via Cmd+D (keycode 2)
  "$VISUAL" key 2 --cmd
  sleep 0.8
  snap_if_allowed "terminal" "03-terminal-split-pane" 0

  # Search bar via Cmd+F (keycode 3)
  "$VISUAL" key 3 --cmd
  sleep 0.5
  snap_if_allowed "terminal" "03-terminal-search-bar" 0
  "$VISUAL" key 53 # Escape
  sleep 0.3

  # Quick Switcher via Cmd+J (keycode 38)
  "$VISUAL" key 38 --cmd
  sleep 0.6
  snap_if_allowed "overlays" "08-quick-switcher-cmd-j" 0
  "$VISUAL" key 53 # Escape
  sleep 0.3

  if [ "$SCREEN_OK" -eq 1 ]; then
    record_clip_if_allowed "terminal" "03-terminal-splits-and-switcher" 5
  else
    record_result "terminal" "video:03-terminal-splits-and-switcher" "BLOCKED" "$OUT_DIR/videos/03-terminal-splits-and-switcher.mp4" "Needs Screen Recording permission"
  fi
}

verify_sftp_tab() {
  # Click SFTP root tab: from Vaults it's at (120+205=325, 82); when on a terminal tab
  # Vaults & SFTP are compact 30px icons at x=120+76+15=211 and x=120+76+30+15=241.
  "$VISUAL" click 241 82
  sleep 0.4
  "$VISUAL" click 325 82
  sleep 0.8
  snap_if_allowed "sftp" "04-sftp-dual-pane" 0
  if [ "$SCREEN_OK" -eq 1 ]; then
    record_clip_if_allowed "sftp" "04-sftp-dual-pane" 4
  else
    record_result "sftp" "video:04-sftp-dual-pane" "BLOCKED" "$OUT_DIR/videos/04-sftp-dual-pane.mp4" "Needs Screen Recording permission"
  fi
}

generate_report() {
  python3 - "$RESULTS_TSV" "$REPORT_MD" "$OUT_DIR/results.json" <<'PY'
import json, sys, datetime
tsv_path, md_path, json_path = sys.argv[1:4]
rows = []
for line in open(tsv_path, encoding="utf-8"):
    parts = line.rstrip("\n").split("\t")
    if len(parts) == 5:
        rows.append(dict(zip(["suite", "check", "status", "artifact", "notes"], parts)))

counts = {}
for r in rows:
    counts[r["status"]] = counts.get(r["status"], 0) + 1

now_iso = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
with open(json_path, "w", encoding="utf-8") as f:
    json.dump({"generatedAt": now_iso, "counts": counts, "results": rows}, f, indent=2)

with open(md_path, "w", encoding="utf-8") as f:
    f.write("# Netcatty GPUI Master Verification Report\n\n")
    f.write(f"- **Generated:** {now_iso}\n")
    f.write("- **Summary:** " + ", ".join(f"**{k}**: {v}" for k, v in sorted(counts.items())) + "\n\n")
    f.write("| Suite | Check | Status | Artifact | Notes |\n")
    f.write("|-------|-------|--------|----------|-------|\n")
    for r in rows:
        f.write(f"| `{r['suite']}` | `{r['check']}` | **{r['status']}** | `{r['artifact']}` | {r['notes']} |\n")
    f.write("\n## Interactive Subsystem Checklist (Wave 4 Manual/Scripted Recording Targets)\n")
    checklist = [
        "01-chrome-traffic-lights.mp4 — Main Window (windowed + fullscreen) & Settings Window macOS traffic lights vs Electron",
        "02-vault-all-8-pages.mp4 — Hosts (+ HostDetailsPanel + HostIconPicker), Keychain, Proxies, Port Forwarding, Snippets, Notes, Known Hosts, Logs",
        "03-terminal-ssh-splits.mp4 — Local PTY + Real SSH (127.0.0.1:22222) + Splits + Focus Mode + Themes + Search + Broadcast",
        "04-sftp-dual-pane-editor.mp4 — Local <-> 127.0.0.1:22222 SFTP (CJK/symlinks/upload/download) + Built-in Code Editor",
        "05-port-forwarding.mp4 — Real -L / -D SSH tunnels reaching container 127.0.0.1:8080/health",
        "06-telnet-sidepanel.mp4 — Real Telnet (127.0.0.1:22223) + Terminal Side Panel (all 8 tools incl. System Manager & AI/Catty)",
        "07-rdp-vnc.mp4 — Real VNC (127.0.0.1:15900 xfce4) & RDP (UTM Windows 11 ARM64)",
        "08-settings-overlays.mp4 — Settings all 9 tabs + Cloud Sync + Quick Switcher (Cmd+J) + Quick Controls + App Lock (draggable titlebar)",
    ]
    for c in checklist:
        f.write(f"- [ ] {c}\n")
PY
  echo "[report] Wrote $REPORT_MD and $OUT_DIR/results.json"
}

check_preflight
check_test_lab

if [ "$SUITE" = "preflight" ]; then
  generate_report
  exit 0
fi

run_cargo_build_and_tests
launch_gpui

case "$SUITE" in
  all)
    verify_chrome_traffic_lights
    verify_vault_pages
    verify_terminal_and_overlays
    verify_sftp_tab
    ;;
  chrome) verify_chrome_traffic_lights ;;
  vault) verify_vault_pages ;;
  terminal|overlays) verify_terminal_and_overlays ;;
  sftp) verify_sftp_tab ;;
  *)
    echo "Suite '$SUITE' ran preflight + lab + build + launch; extend case block for custom target."
    ;;
esac

cleanup
generate_report
