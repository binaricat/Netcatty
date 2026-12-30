# Global alert thresholds in Monitor 0.2.6

Run in the GPUI repository with the regular V1 Monitor reference and a test binary containing the fleet replay. The runner archives revision `d2fa46fc8c50318e1898b60d85cb168e7276d01b` into a new directory. It uses the three synthetic hosts, local sample data and isolated storage. No real credentials, SSH or user profile are needed.

```bash
set -eu
base="$PWD/target/plugin-baseline"
out="$(mktemp -d "$base/rules.XXXXXX")"
python3 -B scripts/dev-macos.py test --offline --print-test-binary >"$out/build.stdout"
cp "$(tail -1 "$out/build.stdout")" "$out/test"
export NETCATTY_VITE_NODE=/usr/local/bin/node NETCATTY_BASELINE_OUT="$out"
bash scripts/plugin-baseline/monitor/alert-rules-check.sh "$out/test" "$base/monitor-reference.9w11rm"
```

The original form has no Cancel button. Switching to Health Checks and back discards edits that were never saved. Reset Defaults immediately saves. The CPU warning threshold should behave as follows.

| Step | On opening | Displayed before leaving | Cumulative global writes |
| --- | ---: | ---: | ---: |
| Type 71 and leave | 80 | 71 | 0 |
| Type 73 and save | 80 | 73 | 1 |
| Type 5 and save | 73 | 10 | 2 |
| Reset Defaults | 10 | 80 | 3 |
| Reopen | 80 | 80 | 3 |

An isolated Electron window records actual number input and button events on the original alert form. The V1 worker replays the values on fresh nodes after each tab change. The native run clicks the fields and buttons and commits text through the input handler. A test-only mirror records the count and value at the storage boundary. The comparison checks all 19 numeric settings and the offline flag immediately after the action and after leaving the tab. It checks that the 19 native number inputs are released on every exit.

In `rules322/alert-rules.t0VLzwkI` all four 760 by 760 cases (English and Chinese, light and dark) passed and released 380 input objects. The reports and screenshots are under this directory. A negative control in `negative.bsQl0c` changed a copy of an unrelated memory threshold to 84. The check rejected it against the original 85. Separate original worker checks under `gc` used 10 open/close cycles per case and matched the same value sequences. Each reclaimed eight roots and kept two empty detached containers within the React test allowance. Timers, observers, receivers and environments reached zero.

These checks cover global rules and reopening the form within the session. They do not establish a process restart, per-panel overrides, delivery of alerts from real servers or long-run memory stability.
