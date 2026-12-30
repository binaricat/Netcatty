#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
SWIFT_SRC="$SCRIPT_DIR/capture-window.swift"
BIN_DIR="$SCRIPT_DIR/.bin"
BIN="$BIN_DIR/capture-window"

ensure_bin() {
  mkdir -p "$BIN_DIR"
  if [ ! -x "$BIN" ] || [ "$SWIFT_SRC" -nt "$BIN" ]; then
    swiftc -O "$SWIFT_SRC" \
      -framework CoreGraphics \
      -framework CoreText \
      -framework ImageIO \
      -framework AppKit \
      -framework ApplicationServices \
      -o "$BIN"
  fi
}

usage() {
  cat <<'EOF'
Usage: visual-compare.sh <command> [args...]

Commands:
  build                                              Compile capture-window helper
  list [--owner <sub >] [--title <sub >]             List on-screen normal windows (JSON)
  find --owner <sub > [--title <sub >] [--index 0]   Find a single window (JSON)
  resize --pid <pid> [--title <sub >] --width <w> --height <h> [--x <x> --y <y>]
  snap --owner <sub > [--title <sub >] [--index 0] [--size WxH] [--pos X,Y] [--shadow] --out <out.png>
  snap-wid <wid> <out.png> [--shadow]                Capture a specific CGWindowID
  crop <in.png> <out.png> <x> <y> <w> <h>            Crop a PNG region (pixel coords)
  compare <left.png> <right.png> <out.png> [left_label] [right_label] [diff.png]
  record --owner <sub > [--title <sub >] [--index 0] --duration <sec> --out <out.mp4>
  record-rect <x> <y> <w> <h> <duration_sec> <out.mp4>
  click <x> <y> [--double]                           Send mouse click at screen coords
  key <keycode> [--cmd] [--shift] [--alt] [--ctrl]   Send virtual key press
EOF
}

cmd="${1:-help}"
shift || true

ensure_bin

case "$cmd" in
  build)
    echo "Built $BIN"
    ;;
  preflight)
    exec "$BIN" preflight
    ;;
  list|find|resize|ax-inspect)
    exec "$BIN" "$cmd" "$@"
    ;;
  snap-wid)
    wid="${1:?missing wid}"
    out="${2:?missing out.png}"
    shadow_flag="-o"
    if [ "${3:-}" = "--shadow" ]; then shadow_flag=""; fi
    mkdir -p "$(dirname "$out")"
    # shellcheck disable=SC2086
    screencapture -x $shadow_flag -l "$wid" "$out"
    sips -g pixelWidth -g pixelHeight "$out" 2>/dev/null | awk '/pixelWidth|pixelHeight/{printf "%s=%s ", $1, $2} END{printf "out=%s\n", "'"$out"'"}'
    ;;
  snap)
    owner=""
    pid_filter=""
    title=""
    index="0"
    size=""
    pos=""
    shadow_flag="-o"
    out=""
    while [ $# -gt 0 ]; do
      case "$1" in
        --owner) owner="$2"; shift 2 ;;
        --pid) pid_filter="$2"; shift 2 ;;
        --title) title="$2"; shift 2 ;;
        --index) index="$2"; shift 2 ;;
        --size) size="$2"; shift 2 ;;
        --pos) pos="$2"; shift 2 ;;
        --shadow) shadow_flag=""; shift ;;
        --out) out="$2"; shift 2 ;;
        *) echo "Unknown arg: $1" >&2; exit 2 ;;
      esac
    done
    { [ -n "$owner" ] || [ -n "$pid_filter" ]; } && [ -n "$out" ] || { echo "snap requires (--owner or --pid) and --out" >&2; exit 2; }
    find_args=(find --index "$index")
    [ -n "$owner" ] && find_args+=(--owner "$owner")
    [ -n "$pid_filter" ] && find_args+=(--pid "$pid_filter")
    [ -n "$title" ] && find_args+=(--title "$title")
    info="$("$BIN" "${find_args[@]}")"
    wid="$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["wid"])' "$info")"
    pid="$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["pid"])' "$info")"

    if [ -n "$size" ]; then
      w="${size%x*}"
      h="${size#*x}"
      resize_args=(resize --pid "$pid" --width "$w" --height "$h")
      [ -n "$title" ] && resize_args+=(--title "$title")
      if [ -n "$pos" ]; then
        px="${pos%,*}"
        py="${pos#*,}"
        resize_args+=(--x "$px" --y "$py")
      fi
      "$BIN" "${resize_args[@]}" || echo "[warn] resize failed; capturing current size" >&2
      sleep 0.35
      # Refresh wid/bounds after resize
      info="$("$BIN" "${find_args[@]}")"
      wid="$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["wid"])' "$info")"
    fi

    mkdir -p "$(dirname "$out")"
    # shellcheck disable=SC2086
    screencapture -x $shadow_flag -l "$wid" "$out"
    sips -g pixelWidth -g pixelHeight "$out" 2>/dev/null | awk '/pixelWidth|pixelHeight/{printf "%s=%s ", $1, $2} END{printf "wid=%s out=%s\n", "'"$wid"'", "'"$out"'"}'
    ;;
  crop)
    in_p="${1:?in}" out_p="${2:?out}" x="${3:?x}" y="${4:?y}" w="${5:?w}" h="${6:?h}"
    exec "$BIN" crop --in "$in_p" --out "$out_p" --x "$x" --y "$y" --w "$w" --h "$h"
    ;;
  compare)
    left="${1:?left}" right="${2:?right}" out="${3:?out}"
    ll="${4:-Electron Baseline}" rl="${5:-GPUI Rewrite}" diff_p="${6:-}"
    args=(side-by-side --left "$left" --right "$right" --out "$out" --left-label "$ll" --right-label "$rl")
    [ -n "$diff_p" ] && args+=(--diff "$diff_p")
    exec "$BIN" "${args[@]}"
    ;;
  record-rect)
    x="${1:?x}" y="${2:?y}" w="${3:?w}" h="${4:?h}" dur="${5:?dur}" out="${6:?out.mp4}"
    mkdir -p "$(dirname "$out")"
    tmp_mov="$(mktemp /tmp/nc-rec-XXXXXX).mov"
    trap 'rm -f "$tmp_mov"' EXIT
    screencapture -x -v -R "${x},${y},${w},${h}" -V "$dur" "$tmp_mov"
    ffmpeg -y -loglevel error -i "$tmp_mov" \
      -vf "scale=trunc(iw/2)*2:trunc(ih/2)*2" \
      -c:v libx264 -preset fast -crf 22 -pix_fmt yuv420p -movflags +faststart \
      "$out"
    rm -f "$tmp_mov"
    ls -lh "$out"
    ;;
  record)
    owner="" title="" index="0" dur="5" out=""
    while [ $# -gt 0 ]; do
      case "$1" in
        --owner) owner="$2"; shift 2 ;;
        --title) title="$2"; shift 2 ;;
        --index) index="$2"; shift 2 ;;
        --duration) dur="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        *) echo "Unknown arg: $1" >&2; exit 2 ;;
      esac
    done
    [ -n "$owner" ] && [ -n "$out" ] || { echo "record requires --owner and --out" >&2; exit 2; }
    find_args=(find --owner "$owner" --index "$index")
    [ -n "$title" ] && find_args+=(--title "$title")
    info="$("$BIN" "${find_args[@]}")"
    read -r x y w h <<<"$(python3 -c 'import json,sys; d=json.loads(sys.argv[1]); print(d["x"],d["y"],d["w"],d["h"])' "$info")"
    exec "$0" record-rect "$x" "$y" "$w" "$h" "$dur" "$out"
    ;;
  click)
    x="${1:?x}" y="${2:?y}"
    shift 2
    exec "$BIN" click --x "$x" --y "$y" "$@"
    ;;
  type)
    txt="${1:?text}"
    exec "$BIN" type --text "$txt"
    ;;
  scroll)
    x="${1:?x}" y="${2:?y}" dy="${3:?dy}"
    shift 3
    exec "$BIN" scroll --x "$x" --y "$y" --dy "$dy" "$@"
    ;;
  key)
    kc="${1:?keycode}"
    shift
    exec "$BIN" key --keycode "$kc" "$@"
    ;;
  *)
    usage
    exit 2
    ;;
esac
