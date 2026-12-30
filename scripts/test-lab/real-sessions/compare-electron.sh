#!/usr/bin/env bash
# Compare GPUI session logs with Electron sessionLogStreamManager on the same raw stream.
#   ELECTRON_SOURCE=/path/to/netcatty/checkout bash scripts/test-lab/real-sessions/compare-electron.sh
set -eu
ROOT="${Q_ROOT:-$HOME/.capy/work/qis21}"
EVID="$ROOT/evidence"
REF="$EVID/electron-ref"
HERE=$(cd "$(dirname "$0")" && pwd)
ELECTRON_SOURCE="${ELECTRON_SOURCE:?set ELECTRON_SOURCE to the Electron checkout}"
mask() {
  grep -v -E 'System information as of|System load|Usage of /|Last login|changelogs|Failed to connect|System restart|^$' "$1" |
    sed -E 's/[0-9]{2}:[0-9]{2}:[0-9]{2}//g; s/Memory usage: [0-9]+%//; s/Processes: +[0-9]+//; s/System load: +[0-9.]+//; s/Swap usage: +[0-9]+%//; s/Users logged in: [0-9]+//; s/Usage of \/: +[0-9.]+% of [0-9.]+GB//'
}
for case in local-auto local-manual ssh-auto ssh-manual telnet-auto telnet-manual serial-auto serial-manual mosh-auto mosh-manual et-auto et-manual; do
  raw_dir="$EVID/$case-raw"
  txt_dir="$EVID/$case-txt"
  [ -d "$raw_dir" ] || continue
  raw=$(find "$raw_dir" -name '*.log' | sort | head -1)
  gtxt=$(find "$txt_dir" -name '*.txt' | sort | head -1)
  node "$HERE/electron-txt-ref.cjs" "$ELECTRON_SOURCE" "$raw" txt "$REF/$case.txt" >/dev/null
  node "$HERE/electron-txt-ref.cjs" "$ELECTRON_SOURCE" "$raw" raw "$REF/$case.log" >/dev/null
  if cmp -s "$raw" "$REF/$case.log"; then r=RAW_BYTE_EQUAL; else r=RAW_DIFF; fi
  if diff -q <(mask "$gtxt") <(mask "$REF/$case.txt") >/dev/null; then t=TXT_MASKED_EQUAL; else t=TXT_MASKED_DIFF; fi
  echo "$case $r $t"
done
