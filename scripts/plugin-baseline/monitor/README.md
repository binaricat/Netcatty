# Monitor V1 reference replay

From the GPUI root run `bash scripts/plugin-baseline/reference.sh` for the pinned two-plugin build, validation and Electron captures.

For an individual replay, prepare the original Monitor checkout at commit `d2fa46fc8c50318e1898b60d85cb168e7276d01b` in an isolated directory, run `npm ci --ignore-scripts` there and point `--source` at that directory. The sibling Electron checkout must have its normal dependencies installed. Use `NETCATTY_HOST_ROOT` to select another host checkout.

```sh
node --expose-gc scripts/plugin-baseline/monitor/replay.mjs \
  --source target/v1-design/monitor --theme dark --locale en \
  --rounds 100 --out target/monitor-baseline/dark
```

The replay writes fifteen V1 trees under the output directory and records the actions, resource checks, and memory samples next to it as `dark-run.json`. Choose `light` or `dark` and `en` or `zh-CN`. The test process starts at noon UTC on 19 December 2026. The plugin mounts in JSDOM and emits updates through its original SDK. Each batch passes the Electron host validators. The replay itself does not capture pixels or open real connections.

Two synthetic SSH hosts return predictable Linux metrics. A third host simulates an RDP probe. The harness never executes supplied commands. It checks five-second automatic polls, changed CPU values, pause, resume and manual refresh. The first round includes the full interaction sequence. Subsequent rounds restore the saved fleet, verify polling restarts and close the page. Each close checks timer cancellation, disconnected observers, restored input hooks, removed environment listeners, and silence for another fifteen seconds. Final disposal checks that no view subscriber remains.

With `--expose-gc`, every ten rounds the script checks weak references to detached roots. React DOM 19.2.4 tracks up to two detached containers in its nested-update counters. The test rejects additional containers and any retained contents. It drains the standalone test process's user timing buffer before sampling because development profiling stores changed props. Both the measured heap and drained record counts are reported. These measurements describe only the reference test process. GPUI and production Electron need independent memory checks.

## Monitor diagnostic exports

Use a GPUI test binary built with ui-tests. The original 0.2.6 package fails the private host binding assertion on its first JSON export. Run the comparison build from the GPUI root.

```sh
NETCATTY_TEST_BINARY="$testbin" NETCATTY_MONITOR_EXPORT_CHECKS=1 bash scripts/plugin-baseline/build-repaired.sh
```

The test selects one disposable host without allowing command execution. It cancels once and writes ten JSON and Markdown pairs from the fleet toolbar and ten more from the host toolbar. The system picker is simulated. Files are read from a temporary directory and the test checks report contents against the actual binding without printing it. Hostnames and diagnostic data are still included.

For a live snapshot and the full ports report, use a directory containing both `monitor.ncpkg` and its matching source in `monitor/`. Use the pinned archive for the original package. For the comparison package apply the Monitor patches listed in `build-repaired.sh` in the same order.

```sh
node scripts/plugin-baseline/monitor/live-macos.mjs "$NETCATTY_HOST_ROOT" "$NETCATTY_SOURCE_PACKAGES" "$testbin"
node scripts/plugin-baseline/monitor/compare-loopback.mjs "$NETCATTY_HOST_ROOT" "$NETCATTY_SOURCE_PACKAGES" "$testbin"
```

The macOS test reads a fleet JSON file and matches CPU, total memory and used memory against a single live SSH sample. Set `NETCATTY_MONITOR_EXPORT_CHECKS=1` for the repaired package to require absence of binding references. The original run reports their presence for comparison. The three-host test uses controlled replies. After refreshing Alpha and filtering to 8043, the complete file and clipboard preview must include listeners 8041 and 8043 and exclude the replaced listener 8042. The test verifies both cancellation and approval with the GPUI test clipboard.

## Grid events across filters

For native builds use the [local GPUI SDK](../../../packages/README.md). Leave `NETCATTY_HOST_ROOT` unset or point it to the GPUI root. Build with
`NETCATTY_MONITOR_GRID_REPLAY=fixed NETCATTY_TEST_BINARY="$testbin" bash scripts/plugin-baseline/build-repaired.sh`.
The SDK is bundled at build time. An existing package retains its original implementation.

The GPUI window captures the first sleeping process cell ID, switches to All,
waits for both rows, then sends the queued click using that original ID.
Pause and wait for Resume to confirm that a subsequent event was processed.
The ID must not refer to alice and Copy Command must remain absent. This is a
semantic event replay. It does not measure pointer timing on a physical device.

For comparison, use `NETCATTY_MONITOR_GRID_REPLAY=control` only when running
`compare-loopback.mjs` directly with a pre-fix package and its pinned sources.
The control requires the wrong row to be selected. Never use that expectation
for a package built with the updated SDK.

## Process selection across refreshes

Use a GPUI ui-tests binary. The following runs use the default loopback servers with synthetic process rows. Leave live child, container and service options unset.

```sh
NETCATTY_MONITOR_PROCESS_REUSE=original NETCATTY_MONITOR_LOOPBACK=1 NETCATTY_TEST_BINARY="$testbin" bash scripts/test-plugin-react-source.sh
NETCATTY_MONITOR_PROCESS_REUSE=repaired NETCATTY_TEST_BINARY="$testbin" bash scripts/plugin-baseline/build-repaired.sh
NETCATTY_MONITOR_PROCESS_REUSE=paused NETCATTY_TEST_BINARY="$testbin" bash scripts/plugin-baseline/build-repaired.sh
```

Select bruno (PID 102), inspect the SIGHUP prompt, and wait for the six-second refresh to replace the user and command. Approve the old prompt. The fixture counts and rejects any request for PID 102 without executing it. Expect one on the original and zero on the repaired package. In paused mode, the second sample comes from the check after approval. Verify that the repaired package requires a new selection. Cancel and then approve copying the new command, comparing the preview and test clipboard with the expected Chinese text, quotes and double space.

For an unchanged selection (alice), a successful repaired run must read the process list immediately before sending the simulated signal and once again after it. Checking the observed PID, user and command cannot distinguish identical replacements or prevent changes between the last sample and delivery.

## GPUI comparison with three loopback SSH servers

Run `NETCATTY_MONITOR_LOOPBACK=1 bash scripts/test-plugin-react-source.sh`
with the pinned sources. The SSH2 fixture compares exact requests and
returns synthetic replies. No signal, service action, container operation,
diagnostic or shell command is executed. Only Alpha accepts details.
Before comparing the hosts, open Alpha's process, service/container and
network tabs. Verify the running and sleeping filters, switch between
containers and services and check the native search controls. Manual
refresh must change process users, service units and ports in the grids.

Select each target via its grid cell event. Check the owner's native
confirmation request, target, button label and destructive flag. Cancel
SIGTERM, container Stop and service Stop. Only the following requests
have matching single-use approval markers in the fixture.

| Request | Synthetic reply | Expected client behavior |
| --- | --- | --- |
| SIGHUP for PID 101 | Success | Show signal and PID, reload the process list |
| Restart queue-worker | Nonzero exit and standard error | Display the error, allow switching back to services |
| Reload cache.service | Success with standard output | Display the reply, reload services |

To test a real signal, add `NETCATTY_MONITOR_SIGNAL_CHILD=1` to the
loopback invocation. The fixture starts a dedicated Node child before
opening the three SSH listeners and uses its PID in the synthetic process
list. The GPUI test checks that PID and the fixture name in both prompts.
Only the exact SIGHUP request for this PID with Alpha's one-use marker can
trigger delivery through the child handle. The SSH server waits for the
child's IPC acknowledgment before replying. Require exactly one SIGHUP,
no SIGTERM, and a clean child exit on IPC disconnect. The shell command
is never run. Services and containers still use synthetic replies.

Check the per-host request order as well as totals. Process and service
reads each occur three times, ports and audit twice. The remaining
comparison run exceeds the process poll interval, so a leaked timer
would cause an extra read.

In Health Checks, reject an empty name and save an HTTP check named
订单接口 with expected status 204. A single Run returns 200 and must fail.
Add TCP port 8041 and a process check. Run All Checks twice and require
1/3 then 3/3 successful results. Only Alpha may receive the exact HTTP,
TCP and process requests generated from the original source (3, 2 and 2
respectively). Bravo must have no checks. After reopening the window,
require the three definitions with no previous successes. Delete them
one at a time and verify that Run All Checks becomes disabled.

The test holds a Bravo response across
window close, then reopens the saved comparison in the same application.
In Cards it holds a new Alpha response and clicks Remove Host on that card.
The server must observe channel close within five seconds before releasing
the response. Only Bravo and Charlie may retain saved bindings. Both must
sample twice more while Alpha stays quiet. This case checks the original
plugin's semantic click handler and real SSH channels in a GPUI test window.

For continuous sampling on macOS add `NETCATTY_MONITOR_SOAK=100` to the
loopback invocation. Each `monitor_sample` line reports the idle connection
count, leases, pending dials, requests, listener and chart counts, resident
footprint and heap usage. The Rust test requires fresh readings from all
three servers before each sample. It then runs the same close, reopen and
revoke checks. The limit is 2,400 samples.

### Live Docker lifecycle and logs

Use an Apple Silicon Mac with Apple Container running. The [Docker
fixture](container-fixture.mjs) checks the image digest before starting a
disposable Linux VM. Docker needs SYS_ADMIN and NET_ADMIN inside that
guest to start the nested worker and set up loopback. Neither the guest
nor the worker has external networking. There are no host directory
mounts or forwarded sockets. The daemon listens only on its guest-local
Unix socket. It imports the [worker](container-worker.sh) from the bundled
BusyBox and musl files. No host Docker context is used.

```sh
container image pull --arch arm64 docker.io/library/docker:27.5.1-dind
NETCATTY_MONITOR_LOOPBACK=1 NETCATTY_MONITOR_DOCKER=1 NETCATTY_MONITOR_SIGNAL_CHILD=1 \
  bash scripts/test-plugin-react-source.sh
```

Require a single queue-worker row from docker ps. Match the plugin's
short ID to the full ID, check running CPU stats, cancel Stop and verify
that the initial PID and start time remain unchanged. Approve Stop, Start
and Restart individually. Check state in the grid and docker inspect
after each action. The test scrolls the virtual grid to the image column
and back using semantic events. Opening Logs must show all five timestamped
start and stop entries in order, including Chinese text. The SSH fixture
only accepts exact worker commands on Alpha and checks the one-use marker
before each action. It executes fixed arguments for its own worker.

The offline guest delegates CPU and memory controllers to the nested
Docker worker. It holds 8, 16 and 24 MiB across the three starts, has
a 128 MiB limit, and processes 4 MiB of synthetic bytes per work cycle.
Compare Docker's MiB values with the worker's cgroup v2 memory counters
within 1 MiB and require the displayed percentage to match within 0.02
percentage points. Compare interval CPU with the change in cpu.stat over
the enclosing sample window, allowing 5 percentage points for partial work
cycles. Check CPU, memory and percentage in the virtual grid and CPU and
memory in the selection summary. Stop must remove the previous values
from both surfaces. The default guest has a one-CPU quota.

With either engine alone, the systemd rows remain synthetic. With neither
flag, the default test still exercises a rejected restart. The worker and
guest are removed on completion, leaving the pre-pulled image in place.

### Live Podman lifecycle and logs

Use the same Mac setup. Choose only one engine for each test. Run the
[repository helper](podman-repo.sh) once to fetch the signed Alpine 3.25
arm64 indexes and Podman 6.2.1-r0 dependencies. It prints a dedicated
temporary directory. Keep it for repeated offline tests, then remove it.

```sh
container image pull --arch arm64 docker.io/library/alpine:latest
repo=$(bash scripts/plugin-baseline/monitor/podman-repo.sh) || exit 1
NETCATTY_MONITOR_APK_REPO="$repo" NETCATTY_MONITOR_PODMAN=1 \
  NETCATTY_MONITOR_LOOPBACK=1 NETCATTY_MONITOR_SIGNAL_CHILD=1 \
  bash scripts/test-plugin-react-source.sh
```

The fixture checks the Alpine digest and installs packages with apk
signature verification in a separate offline VM. It uses vfs storage,
file events and k8s-file logs. The guest runs its supervisor in a
separate cgroup and delegates CPU and memory accounting to children.
The worker has a 128 MiB limit and keeps 8, 16 and 24 MiB in memory on
initial start, Start and Restart. The outer VM limits resources and
the nested worker has no additional PID limit.

The SSH responder uses the Podman sections only. It checks the command,
engine, short ID and approval before each operation. Require the same
lifecycle, image and log checks as Docker. The selected row and grid
must match Podman CPU and memory text, including the grid's memory
percentage. Stop must clear previous values. The fixture brackets each
running stats sample with cgroup v2 reads for that exact worker. Allow
1 MiB for accounting variation, 0.02 percentage points for memory display
rounding and 30 ms for CPU start-time and tick rounding on this image.
This checks average CPU usage from startup, not an instantaneous peak.
Podman runs as root by default.

### Rootless Podman and same-name containers

Add `NETCATTY_MONITOR_ROOTLESS=1` to the live Podman command above.
Optionally combine it with `NETCATTY_MONITOR_DUAL_CPU=1`. The offline
Alpine supervisor creates a temporary account, subordinate ID ranges and
a delegated cgroup subtree for the login session and nested container.
Check UID 1000, zero effective capabilities, Podman rootless mode and the
worker's real and effective UIDs. A separate root-owned queue-worker runs
in the same disposable guest. Only the user's worker may appear in the
list. Compare the root-owned PID and start time after each action and
after removing the user's worker.

The nested runtime cannot mount another proc filesystem in this guest.
Only the rootless fixture uses `--pid=host`, sharing the offline Linux
guest's PID namespace. No macOS process namespace, host mount or Podman
socket is provided. This validates Podman ownership and operations, not
PID isolation. Do not run the worker script on a real server.

### Multi-core container CPU

Set `NETCATTY_MONITOR_DUAL_CPU=1` on either live engine command above.
The fixture checks the parent CPU quota using cpu.max. Apple Container
may expose more online CPUs than the quota. The nested worker runs two
CPU-bound jobs writing to /dev/null. Each has a 90-second limit in the
guest. Require every running sample to exceed 100% and match the original
engine text in both the selected row summary and virtual grid on initial
selection, Start and Restart. Check removal on Stop.

For Docker, use the change in worker usage_usec over the enclosing sample
interval. Derive interval length from the first eight aggregate /proc/stat
CPU fields at 100 Hz divided by online CPUs. Keep the five percentage
point tolerance for different sample boundaries. Podman reports a lifetime
average, so give both jobs time to run before the first sample and check
the process start time and cgroup counters as in the one-CPU case.

### Live systemd service reload

On a Mac with Apple Container running, pre-pull the Debian image and run
the comparison with the original Monitor package. The disposable guest
installs systemd, procps, rsyslog and bsdutils from the Debian repositories and needs outbound
access during startup.

```sh
container image pull --arch arm64 docker.io/library/debian:bookworm-slim
NETCATTY_MONITOR_LOOPBACK=1 NETCATTY_MONITOR_SIGNAL_CHILD=1 NETCATTY_MONITOR_SYSTEMD=1 \
  bash scripts/test-plugin-react-source.sh
```

The optional [guest](systemd-fixture.mjs) has no host mounts. Its PID 1
starts a dedicated cache.service. The loopback SSH fixture returns only
the test units from systemctl list-units and substitutes updated.service
for worker.service by actually stopping and starting those units on the
manual refresh. Cancel Stop, then approve Reload, Stop, Start and Restart
in order. Each action needs its own confirmation marker and exact SSH
request. The guest only receives a fixed argument list. A target retains
the stopped unit so the original Monitor can select it for Start.

Require six service reads, including one after every approved operation.
Check the plugin's fallback notice after each silent systemctl success.
Reload must deliver a single HUP without replacing the instance. Stop
must remove the old process, report MainPID 0 and display inactive/dead.
Start and Restart must each yield a new live PID and InvocationID with
active/running in the grid. Container rows
and the Docker error remain synthetic. No received shell text runs in the
guest or on the host. The runner removes its guest and retains the image.


#### Service journal in the GPUI editor

The same opt-in run starts journald inside the guest. The initial cache
process writes 60 history entries, then each of the three instances emits
one info, one warning and one error message with Chinese text. Only Alpha
may request the fixed journalctl combinations for cache.service. The
runner compares the original command strings and passes a fixed argument
list to the guest. Check the semantic value and native read-only editor
after each response.

| Control | Expected rows |
| --- | --- |
| Open Logs, default 120 | 69 |
| Last 50 | 50 including 41 history entries |
| Last 500 | 69 |
| Warn+ | 6 |
| Errors | 3 |
| Refresh after a new error from the running cache process | 4 |

The log range, priority and refresh tests dispatch semantic events to the
original controls. Opening and closing use GPUI clicks. Closing must release
the native editor. This opt-in test grants clipboard.write in its temporary
profile. Enter FRESH-追加 in the native filter, then cancel and approve
Copy Logs in separate previews. Both previews must contain just the newly
appended line. The GPUI test clipboard must retain its sentinel on cancel
and match that line on approval. Monitor 0.2.6 shows Copy failed when the
user cancels.

#### System logs and out-of-order replies

The same run clears the native filter and opens System Logs. The guest
uses systemd-cat to write three independent entries to the system journal.
Require two test entries for Warn+, one for errors and three for all levels.
Switch to syslog, where rsyslogd writes a distinct Chinese marker from a
private socket, and then back to journald. Neither source may display the
other source's marker. Check both the published text and the native editor.
The guest has no host volume. This does not test dmesg or macOS logs.

To exercise delayed delivery, set NETCATTY_MONITOR_LOG_RACE=1 in addition
to the original loopback and systemd flags. The SSH fixture withholds the
all-level journal until syslog has been displayed. Monitor 0.2.6 at the
pinned commit fails with `late journal replaced syslog`. To test the
[isolated patch](log-order.patch) with the same GPUI test binary, use

```sh
NETCATTY_MONITOR_LOG_RACE=1 NETCATTY_MONITOR_SYSTEMD=1 NETCATTY_MONITOR_SIGNAL_CHILD=1 \
  NETCATTY_TEST_BINARY="$binary" bash scripts/plugin-baseline/build-repaired.sh
```

The repaired run checks that syslog stays visible after late delivery,
then switches back and requires all three journal markers. The build also
runs [the React handler check](log-order.mjs) with both late success and
late failure, verifies the text sent to the copy bridge, and checks that
a stale completion cannot enable copying while a newer request is pending.
Use only fresh test profiles with these comparison packages.

#### Kernel logs on Alpine and Debian

The [kernel fixture](kernel-fixture.mjs) uses separate offline arm64 VMs
with no host mounts. It writes 130 numbered messages into each guest's
own kernel log. On these images journalctl and the usual log files are
absent, so the initial journald selection falls back to dmesg. A successful
original-busybox run **reproduces a defect**. The first panel has 120
messages, then choosing dmesg shows `(no log output)` even though message
130 remains readable. BusyBox rejects -T, but tail exits successfully and
suppresses the intended retry.

```sh
container image pull --arch arm64 docker.io/library/alpine:latest
container image pull --arch arm64 docker.io/library/debian:bookworm-slim
NETCATTY_MONITOR_LOOPBACK=1 NETCATTY_MONITOR_KERNEL=original-busybox \
  bash scripts/test-plugin-react-source.sh
for variant in busybox debian; do
  NETCATTY_MONITOR_KERNEL="$variant" NETCATTY_TEST_BINARY="$binary" \
    bash scripts/plugin-baseline/build-repaired.sh || exit 1
done
```

Run separately from systemd and container engine scenarios. The
[comparison patch](dmesg.patch) retries plain dmesg before piping to
tail. C.UTF-8 preserves Chinese text on Debian's util-linux. Verify
the guest's timestamp format, first and last markers, 120 and 50 lines,
and one new Chinese entry after refresh. Check the native read-only
editor and clipboard preview, cancel once, then approve and compare the
copied value. Only the comparison packages include this patch.

#### Restricted kernel and syslog access

Use the same pinned Alpine image. The fixture boots only the offline guest
with `sysctl.kernel.dmesg_restrict=1`. Run the collectors as UID 65534
and confirm that plain dmesg actually returns a permission error.

```sh
NETCATTY_MONITOR_LOOPBACK=1 NETCATTY_MONITOR_KERNEL=original-restricted \
  bash scripts/test-plugin-react-source.sh
NETCATTY_MONITOR_KERNEL=restricted NETCATTY_TEST_BINARY="$binary" \
  bash scripts/plugin-baseline/build-repaired.sh
```

The original package reproduces an empty result both for the journald
fallback and for explicit dmesg. The comparison patch keeps the kernel
error visible in both. Each run also checks an unreadable messages file,
a readable messages file, syslog taking precedence, and a return to the
updated messages file when syslog becomes private. Check the GPUI editor,
cancel clipboard approval once, then approve and verify the final text.
Only fixture setup runs as guest root. No host logs or mounts are used.

## Isolated shared SSH transport

From the GPUI root, run the transport checks separately from the package replay.

```sh
cargo test --offline --locked -p netcatty-transport --lib -- \
  plugin_host::bindings:: plugin_host::monitor::shared_session:: --test-threads=1
```

A loopback SSH server accepts exactly one transport and drops its TCP listener.
The server echoes shell data and holds two fixed exec requests from separate
binding owners. Only after the first channel closes and the shell echoes again
can the second command finish. The fixture does not execute commands or load
installed plugins. The two owners exercise the same host authorization and
transport paths used by the GPUI command handler. The binding tests also cover
failed writes, grant rotation, revocation and reopening the host registry.

## Native workbench and Electron screenshots

Use Node 24.19 or later with the sibling checkout's native dependencies and
a macOS Metal session. The first command prints the new reference directory.
Use that path for REFERENCE. The native capture builds both locales from one
package. Set NETCATTY_TEST_BINARY only when reusing a matching test binary.

If Vite's native dependencies require the system Node version, set
`NETCATTY_VITE_NODE=/usr/local/bin/node` for the reference command.

```sh
node scripts/plugin-baseline/monitor/reference.mjs
export NETCATTY_BASELINE_OUT="$(mktemp -d "$PWD/target/plugin-baseline/native-monitor.XXXXXX")"
NETCATTY_BASELINE_FLEET=1 NETCATTY_BASELINE_LOCALE=both bash scripts/plugin-baseline/gpui/capture.sh
for lang in en zh-CN; do
  ../netcatty/node_modules/.bin/electron scripts/plugin-baseline/compare.cjs \
    "$REFERENCE/$lang" "$NETCATTY_BASELINE_OUT/$lang" "$NETCATTY_BASELINE_OUT/diff-$lang" --record-only
done
```

Each side captures 15 states in two languages, two themes and two widths.
The test entry wraps an isolated stock checkout with the same fixture and
clock as the Electron reference. It records the simulated time, pending polls
and three sample counts in the test profile. The GPUI test sends UI actions,
waits for the target page and verifies six samples per host, no extra samples
during a 15-second pause, then seven on restart and eight on manual refresh.
By the end of the pause the fixture must have received stats, RDP, disk,
GPU, process, service, port and audit requests. Unknown requests fail the run.
The 100-cycle reference cleanup checks are independent of this native run.
Pausing also requires the Stale label after the last sample ages for 15 seconds.
Rebuild fixed-clock packages if they predate this check. Earlier test packages
reset the clock when a second page loaded. This hid the stale status even with
the correct sample counts. Inspect both screenshots alongside the recorded
differences, including the return to Live after resuming. Recording alone
does not establish visual acceptance or a strict comparison pass.

The comparison also measures both horizontal edges of the terminal button
on the alerts page. The last button of the narrow toolbar exposed a build
that rounded every label with a color transition up to a whole pixel.
On the Chinese services page, also check that the selected caption and the
count are visible on one line. Also check the active underline and each visible
input rectangle in the alerts form. The English narrow frame has no visible
underline. These guards run even in recording mode.
Run the negative cases with
`node --test scripts/plugin-baseline/monitor/{toolbar-ink,alerts-check}.test.cjs`.

## Input and separator checks

Pass two completed reference runs, English first. Use Node with the same native dependencies as the Electron checkout. The native test binary and package directory must come from the checkout under test.

```sh
node scripts/plugin-baseline/monitor/maxlength.mjs "$EN_REFERENCE" "$ZH_REFERENCE"
node scripts/plugin-baseline/splitter/check.mjs "$NETCATTY_TEST_BINARY" "$NETCATTY_SOURCE_PACKAGES" "$EN_REFERENCE" "$ZH_REFERENCE"
bash scripts/test-plugin-react-source.sh
bash scripts/plugin-baseline/notebook/check.sh
```

The length probe records 14 checks per field and theme, including a rejected key after a replacement and the following undo and redo. Two fields in two languages and two themes give 112 checks. It uses a renderer-local paste event followed by Chromium insertion. The GPUI replay uses the test platform's private clipboard and actual field actions. Neither exercise reads the user's clipboard. Input method candidates remain local in GPUI until commit. Native tests check the committed result, not the timing of intermediate browser events.

The separator replay measures both the painted line and its larger interactive area. The native and Electron captures share the original welcome fixture. Drag and release checks run separately from the native hover screenshots. The font fixture imports the same JetBrains Mono weights as the Electron entry point. Keep older screenshot sets separate when comparing results.

## Vertical resize

Use the same two reference folders as the length probe. The first command
prints a new Electron reference directory. Pass that directory as the last
argument of the second command. The test binary and packages must come from
the same source build.

```sh
node scripts/plugin-baseline/monitor/resize.mjs "$EN_REFERENCE" "$ZH_REFERENCE"
node scripts/plugin-baseline/monitor/native-resize.mjs "$NETCATTY_TEST_BINARY" "$NETCATTY_SOURCE_PACKAGES" "$RESIZE_REFERENCE"
```

Electron uses the two recorded Monitor trees and native mouse input. GPUI
runs the package, drives the grip at the same coordinates through the headless
window, and sends text and dialog button events through the view session.
The image check covers the four borders, visible grip, text edges at the
minimum and restored heights, horizontal-only motion, and reopening. Keyboard
focus and actual editing are covered in the separate full-window tests.
These checks do not certify full-page pixel equality.

## Search fields

Run the Electron replay against the two pinned reference folders. This checks
the welcome, processes, services and network fixtures in both themes.
The isolated control retains focus through typing, clearing with Escape,
another Escape on the empty input and a click on the cancel decoration.
The active plugin also has a page-level Escape shortcut. See
`search-active.mjs` for the separate worker replay. The report
includes values and event order in search.json under each locale.

```sh
node scripts/plugin-baseline/monitor/search.mjs "$EN_REFERENCE" "$ZH_REFERENCE"
bash scripts/test-plugin-react-source.sh
```

The second command builds both original source packages. It exercises search
on the native Monitor welcome page and verifies release on disposal.
Set `NETCATTY_MONITOR_LOOPBACK=1` to include all three host detail pages.
Clicking clear restores the rows and retains focus. Escape returns to the
unfiltered fleet and releases the detail field, including when the service
query is empty. Composition tests send marked text to the native control. OS candidate selection and
cancellation are outside these replays.

## Live macOS metrics over loopback SSH

On macOS, set `NETCATTY_HOST_ROOT` to the prepared Electron checkout and run
`NETCATTY_MONITOR_LIVE_MACOS=1 bash scripts/test-plugin-react-source.sh`.
With an existing pinned build, run this single check from the GPUI root.

```bash
node scripts/plugin-baseline/monitor/live-macos.mjs \
  "$NETCATTY_HOST_ROOT" "$NETCATTY_SOURCE_PACKAGES" "$NETCATTY_TEST_BINARY"
```

The packages directory must contain the original Monitor 0.2.6 source under
`monitor` and its `monitor.ncpkg`. Use only the checked git archive from
`d2fa46fc8c50318e1898b60d85cb168e7276d01b`. The harness imports that source
to generate the primary command, checks a fixed SHA-256 digest and runs the
local command only when the SSH request matches exactly. A dedicated
loopback endpoint accepts the generated key. No interactive shell, password
authentication or forwarding is provided.

The command reads live aggregate system counters, including CPU, VM, disk,
network, uptime and load. The fixture replaces the hostname and retains
only the root disk before returning metrics to the test window. The harness
records request kinds and the latest expected CPU and memory percentages
in a disposable directory. The single-host fleet averages must match those
percentages together. Darwin embeds disks in the primary response and does
not request the separate Linux disk and GPU probes.

At a one-second polling interval the SSH fixture withholds two primary
results. For each, the single host must leave the online count while the
previous trace stays visible. No parallel primary command may start. Release
the first result before the command deadline and verify both averages.
For the second, wait for a visible timeout, release the expired result and
hold the retry. The host must stay offline until the retry returns. The log
reports whether the original channel was still writable when released.
An already closed channel demonstrates transport cancellation only.

After reconnecting, use the original Health Checks form to query a real
HTTP listener owned by the test on an ephemeral loopback port. Its first
GET /ready returns 503. Three subsequent Run All Checks rounds must see
204 and an open TCP port. The fixture starts a disposable sleep process
with a random argument zero, checks its PID, stops that child and starts
another with the same label. Require UP (1), DOWN and UP (1) in sequence
with totals 3/3, 2/3 and 3/3. The server verifies the pinned template
hashes before substituting the port and label. Only exact matches are
accepted. No command text from SSH is executed.

The test disconnects the transport, waits for recovery, hides and resumes
the panel, evicts the cached page and disables the plugin with a response
outstanding. It checks that the view stays released, no new request arrives
and the idle transport closes under a shortened test timeout. The default run does not exercise process lists. Neither mode tests service
control or a remote macOS SSH daemon.

### Windows and BSD log replay

Run from the GPUI root with the prepared Electron checkout and a current
GPUI test executable. The opt-in replay uses ssh2, tsx and ssh-keygen.

```sh
NETCATTY_MONITOR_PLATFORM_LOGS=1 NETCATTY_HOST_ROOT="$NETCATTY_HOST_ROOT" \
  NETCATTY_TEST_BINARY="$NETCATTY_TEST_BINARY" bash scripts/plugin-baseline/build-repaired.sh
```

[The loopback SSH server](platform-logs.mjs) accepts a fresh test key and
matches requests against the rebuilt collectors. It never executes them.
Each system gets a separate temporary profile. The Windows case starts
with an English cmd.exe rejection on stderr, then checks the PowerShell
probe, warning/error/all filters, line limit, access denial and recovery.
FreeBSD, OpenBSD and NetBSD switch from syslog to dmesg and back. Each
window checks copy cancellation and approval with the test clipboard,
then closes the viewer and releases the plugin. Set
`NETCATTY_MONITOR_OUTAGE=repaired` as well to check Linux disconnects.

This exercises the GPUI client, plugin worker and SSH transport. It cannot
verify remote shell parsing, localized errors, event permissions or BSD
file locations. Run on real targets before claiming platform coverage.

### Unified log over zsh on macOS

This optional test requires macOS with `/usr/bin/log emit`, the prepared
Electron checkout, and a GPUI test binary with the Darwin log scenario.
Use the same pinned original source and package directory as above.
Run from the GPUI root.

```sh
NETCATTY_MONITOR_DARWIN_LOGS=original-darwin \
  node scripts/plugin-baseline/monitor/live-macos.mjs \
  "$NETCATTY_HOST_ROOT" "$NETCATTY_SOURCE_PACKAGES" "$NETCATTY_TEST_BINARY"
NETCATTY_MONITOR_DARWIN_LOGS=darwin \
  NETCATTY_HOST_ROOT="$NETCATTY_HOST_ROOT" NETCATTY_TEST_BINARY="$NETCATTY_TEST_BINARY" \
  bash scripts/plugin-baseline/build-repaired.sh
```

The original run **reproduces a defect**. The default zsh builtin named
`log` reports too many arguments. The [comparison patch](darwin-logs.patch)
selects the absolute path. The [fixture](darwin-logs.mjs) accepts only the
expected Monitor command strings and runs locally constructed queries with
an additional random subsystem predicate. It emits three public test messages
in that subsystem, which may remain in the system log. The service list
is synthetic. The editor must show the error marker on Warn+, both markers
on All and only the error on Errors. Refresh adds a Chinese marker. Check
the copy preview, cancellation and approval with the test clipboard.
The original run also checks that choosing journald on Darwin requests
the same macOS command under the wrong title. With the [source selection
patch](log-sources.patch), the Darwin viewer offers the unified log,
syslog and dmesg. Selecting syslog must request a tail of
`/var/log/system.log`. The fixture runs tail against a dedicated temporary
file with a Chinese marker. It never reads the machine's system.log.
Switching back must preserve the selected error filter and remove the file
marker. Close Logs removes the focused action. Escape should still return
to Fleet.

The [React handler test](log-order.mjs) verifies the Linux, Darwin, BSD
and Windows source lists using synthetic replies. It opens logs with a
Darwin hint, then delivers a Windows sample while the first read is
outstanding. The Windows event log must survive late delivery and receive
the selected priority. These checks do not execute PowerShell or read a
remote Windows or BSD machine.

### Live macOS process control

Add `NETCATTY_MONITOR_LIVE_PROCESS=1` to the macOS command above to opt in.
The temporary profile also allows `ui.interact`. On the Processes tab the
fixture starts a short-lived Perl child that alternates work and sleep so
it appears in the top 150. Run the original digest-pinned process collector
locally. Forward only that child's row with the user name replaced.
Cancel Terminate, refresh, and verify the same PID remains. Confirm
Terminate and require the exact SSH request for that PID, a single-use
approval file and an OS exit event reporting SIGTERM. The fixture uses its
own child handle and never executes the received command. Verify the row
disappears on the automatic reload, then press Escape to return to the
fleet after the triggering button has disappeared.

### Health summary after deleting successful checks

The pinned Monitor counts all previous successes even after a check is
deleted. The SSH test records this counter separately so its process
results cannot be mistaken for a passing deletion check. The original
component also reproduces the issue in React DOM without GPUI. Compare
that source with an isolated copy using the one-line plugin fix. Run from
the GPUI root with the same pinned build and prepared Electron dependencies
as above. The copy is for diagnosis only and must not replace the baseline.

```bash
set -eu
probe="$PWD/scripts/plugin-baseline/monitor"
scratch="$(mktemp -d)"
cp -R "$NETCATTY_SOURCE_PACKAGES/monitor" "$scratch/monitor"
node "$probe/health-summary.mjs" "$NETCATTY_HOST_ROOT" "$scratch/monitor" original
(cd "$scratch/monitor" && git apply "$probe/health-summary.patch")
node "$probe/health-summary.mjs" "$NETCATTY_HOST_ROOT" "$scratch/monitor" fixed
node "$PWD/packages/plugin-sdk/experiments/react-source/build.mjs" \
  "$scratch/monitor" "$scratch/monitor.ncpkg" --release
node "$probe/live-macos.mjs" "$NETCATTY_HOST_ROOT" "$scratch" "$NETCATTY_TEST_BINARY" \
  >"$scratch/health.log" 2>&1
grep -Fx 'health summary after deleting a successful check: 2 / 2 OK' "$scratch/health.log"
```

## Visibility, background alerts and resume

Run in the GPUI checkout on macOS with Docker, the local
`netcatty-gpui-test-host:local` image, cached dependencies and the sibling
Monitor and SDK checkouts. The SSH test builds the original Monitor 0.2.6
from its pinned revision. It creates a disposable profile, SSH keys and a
loopback server that accepts only the three known read-only probes.

```sh
CARGO_PROFILE_DEV_DEBUG=0 cargo +1.100.1 test --offline --locked -p netcatty-domain --lib plugin_semantic
CARGO_PROFILE_DEV_DEBUG=0 cargo +1.100.1 test --offline --locked -p netcatty-transport --lib plugin_host::qjs::viewport_tests
python3 -B scripts/plugin-baseline/monitor/live-ssh.py
```

The domain test uses 3,000 text cells and 100 acknowledgements. Unchanged
frames share their index. A later edit leaves the displayed snapshot intact
and releases the old value when that snapshot goes away. In the runtime
test, two pages share one worker. Hide and show one page 100 times while
the other receives notifications. The hidden page still validates each
change, including intermediate changes. On return only the latest result
is sent, and only if something changed. A hidden page with an invalid
update must report failure immediately. Closing while hidden must not
publish a pending snapshot.

The native SSH check verifies connection loss and recovery before hiding
the page. After draining in-flight events for 1.6 seconds it requires
background sampling during a further 3.2 seconds without replacing the
snapshot in the shell. Reopening must show a fresh live chart on the same
mount. The check hides the page again, advances the eviction clock by
301 seconds and verifies that requests stop and the page is released.
It then disables the plugin with a pending disk probe and checks that a late
reply cannot restart collection. See `target/plugin-baseline/monitor-ssh.*/`
for the revision, event log and native report. This checks that background
sampling remains available for alerts. It does not simulate a threshold
crossing or prove that the plugin did no background computation.

The independent two-page example also checks the visibility hook. The
foreground clock advances normally while the hidden snapshot stays put.
On return, the view must have saved its draft and counted background alarms
without running the visible clock for each alarm. Both pages must be
released on disable.

```sh
work="$(mktemp -d "$PWD/target/visibility.XXXXXXXX")"
node packages/plugin-sdk/experiments/react-source/build.mjs \
  "$PWD/scripts/plugin-baseline/visibility" "$work/visibility.ncpkg"
binary="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
NETCATTY_TEST_VISIBILITY="$work/visibility.ncpkg" "$binary" --ignored --nocapture \
  shell::plugin_settings_tests::visibility::explicit_refresh_pauses_per_page_while_alarms_and_drafts_progress
```

## Desktop protocol heartbeats

On macOS arm64, start Apple container and prepare a GPUI UI test binary
and the original Monitor 0.2.6 package. Set NETCATTY_SOURCE_PACKAGES to
the directory containing that package. From the GPUI root run

```sh
container image pull --arch arm64 docker.io/library/alpine:latest
export NETCATTY_TEST_BINARY="$(python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
bash scripts/plugin-baseline/monitor/desktop-probes.sh "$NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"
```

The script checks the Alpine image digest, downloads signed Alpine 3.25
packages for xrdp and TigerVNC and starts both servers in a networkless
guest. For offline reruns export NETCATTY_DESKTOP_REPO pointing at a
prepared directory containing main/aarch64 and community/aarch64 with
the signed indices and packages. The Python relay listens on temporary
loopback ports, forwards only the initial protocol exchange through
container exec and never authenticates or creates a client desktop session.

The test grants storage and vault metadata in an empty profile, adds
both hosts through the picker, checks the nondefault ports and verified
banners, then pauses. Manual refresh first receives a truncated RFB banner
(TCP reachable, protocol unverified), then a connection refusal after
the VNC listener closes. The RDP banner must remain verified. The relay
reopens the same port, the test refreshes and starts polling again.
The relay then withholds the next real RDP reply while the test removes
that host. The connection must close before the heartbeat timeout, the
saved grants must contain only the VNC host and VNC must keep polling.

The transport tests cover truncated RDP, negotiation refusal, silent peers,
cancellation during reads, and capacity across five independent runtime
binding stores. They open 48 concurrent loopback sockets, reject extra
requests without connecting and check reuse after cancellation and revocation.

```sh
cargo test --offline --locked -p netcatty-transport --lib -- --test-threads=1 plugin_host::bindings:: plugin_host::monitor::
```

## GPUI multi-host comparison

For a local check without Docker, run the source suite with the loopback flag.
Run npm ci and npm run build:plugin-runtime-deps in GPUI first. The script uses the local ssh2 and tsx packages.

```sh
NETCATTY_MONITOR_LOOPBACK=1 bash scripts/test-plugin-react-source.sh
```

This runs the same Rust comparison test against three temporary SSH endpoints
bound to 127.0.0.1. Each accepts only the generated client key and exact
collector strings from the pinned source. Replies are synthetic. The test
checks pair switching, pause, one-shot refresh, resume, late replies after
close, saved state on reopen and eventual transport disposal. Use the Docker
workflow below for the longer stress runs and process leak reports. Use
`live-ssh.py` for collection on a real Linux system.

To reproduce stale samples and SSH recovery, export NETCATTY_HOST_ROOT and
NETCATTY_TEST_BINARY as absolute paths to the prepared host checkout and
current GPUI UI test binary. Run both commands from the GPUI root.

```sh
NETCATTY_MONITOR_OUTAGE=original NETCATTY_MONITOR_LOOPBACK=1 bash scripts/test-plugin-react-source.sh
NETCATTY_MONITOR_OUTAGE=repaired bash scripts/plugin-baseline/build-repaired.sh
```

The fixture withholds Bravo's primary response until the sample expires,
then disconnects that request and its first retry. Alpha and Charlie continue
sampling. With fleet-averages.patch the two online hosts average 45.0% CPU
and 50.0% memory. The original retains 45.7% and 58.3% and may request a
Windows probe after a dropped Linux session. The fixture rejects that probe
without executing it and fails the repaired run if it occurs. After automatic
recovery both packages must report three hosts at 45.7% and 58.3%.

The repaired build also applies [host-lifetime.patch](host-lifetime.patch).
Its engine tests hold SSH, RDP, VNC and service responses across host removal,
then check that late results cannot write alerts for a replacement entry.
They fill all 12 slots and remove two queued hosts before releasing the slots.
The same hosts must still work when added again. A retained host must keep its
history and resolve the offline alert after recovery. The GPUI loopback test
separately removes Alpha during a real SSH request, checks channel closure,
and verifies that Bravo and Charlie continue sampling. It does not simulate
a panel replacement on a real RDP or VNC server.

Run from the GPUI root on macOS. This requires the same pinned source,
cached npm dependencies, SDK checkout and prebuilt local SSH image as
`live-ssh.py`. Set `NETCATTY_TEST_BINARY` to reuse a current UI test build.

```sh
NETCATTY_MONITOR_LEAKS=1 python3 -B app/src/shell/plugin_settings_tests/source_monitor/compare.py
```

The original Monitor 0.2.6 requires at least two selected hosts. To switch
between two different pairs the fixture starts three temporary loopback SSH
servers with independent ports, host keys and request logs. They only return
fixed-format Linux samples for the three approved probes. No plugin command
runs on a server. Alpha, Bravo and Charlie report 21%, 47% and 69% CPU.
The runner uses a new empty vault, private home and temporary client key. It
removes the servers, key and profile on exit. The pinned revision, per-host
event logs and native test report remain in `target/plugin-baseline/monitor-compare.*`.

The test selects the three hosts through the native approval dialog. It
opens Compare, selects Alpha + Bravo, restores all three, then selects Bravo
+ Charlie. It checks host marks, CPU readings, the count and plotted lines.
The interval and host chips use the mounted controls' view events. The
approval dialog, Compare, Pause, Refresh and Start use pointer clicks.
Compare limits what the page displays, while refresh covers the entire
panel. During pause, one manual refresh must collect exactly one new primary
sample from each host and automatic sampling must stay paused. Start must
restart sampling.

The Bravo server then delays one reply. The test removes the primary
window while the plugin is enabled, keeps the app running and checks that
the page, controller, shell and active SSH request are released before
allowing the reply through. The late response must not recreate a page or
cause additional probes. Only after this check does the test shorten the
idle SSH cache lifetime in its own process and verify all connections
expire. It opens a new primary window in the same app and profile, grants
the fixture permissions again, checks the saved Bravo + Charlie comparison
and waits for fresh samples from all three hosts. Finally it verifies the
separate plugin disable path and closes the second window. An ordinary
non-ignored test named `secondary_window_close_keeps_primary_plugin_host_until_app_quit`
checks that closing Settings leaves the primary plugin service available.

Omit `NETCATTY_MONITOR_LEAKS` to skip the macOS leak check. These tests
cover view state and lifetime during actual window removal, separate from
hiding a window in the tray, screenshot comparison and long-running memory
measurements.

## Phase 5 · Monitor window lifetime and sampling on macOS

Use the same local Docker image and pinned source as the comparison test.
The runner only publishes ports on loopback. Three SSH fixtures accept the
original probes and emit controlled readings. The fixtures, profile and keys
are temporary. Each invocation launches a separate GPUI test process.

```sh
runner=app/src/shell/plugin_settings_tests/source_monitor/compare.py
export NETCATTY_TEST_BINARY="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary)"
NETCATTY_MONITOR_CYCLES=100 python3 -B "$runner"
NETCATTY_MONITOR_SOAK=120 NETCATTY_MONITOR_CYCLES=3 python3 -B "$runner"
NETCATTY_MONITOR_CYCLES=100 NETCATTY_MONITOR_LEAKS=1 python3 -B "$runner"
NETCATTY_MONITOR_SOAK=1500 NETCATTY_MONITOR_CYCLES=3 python3 -B "$runner"
```

In the first command with 100 cycles, a single test application keeps the
same vault and package. Each round pauses polling, scrolls down and back,
adds and removes Alpha, manually refreshes once, resumes, then disables
Monitor during a blocked Bravo probe. The fixture delivers a late reply
after the view and active requests are gone. Re-enabling must restore
Bravo + Charlie and collect fresh data. Each primary-window close checks
weak references to the shell, controller, mount and tree, the notification
listener count, and the shared SSH pool. Only after checking active leases
and pending dials does the isolated process shorten the idle transport
timeout for eviction. It restores the timeout before reopening. The final
close checks silence for over two refresh intervals.

The second run first checks 120 live updates, then exercises three close
cycles after the history has grown. At every update the previous tree
must be released, all three hosts must advance, and the two selected hosts
must have the expected CPU values, selections and plots. The plugin keeps
up to 1,200 points per host for one hour. This run observes a growing
history and its disposal, not an hour at full retention.

Keep memory measurements separate from leak diagnostics. The macOS
`leaks` tool records allocation stacks, which can add hundreds of MiB to
the measured process. The third run enables those diagnostics on the
100-cycle sequence. The runner checks the exit report independently of
per-round resource checks, since reachable references may survive a
window close yet disappear when the process exits.

The fourth run leaves allocation tracing off. The pinned plugin keeps
at most 1200 points per host, so the report separates rounds 1201 to 1500
under `afterHistoryLimit`. Compare the medians of the first and last 60
updates of that interval, and inspect the slope and raw samples. Each
sample requires fresh replies from all three hosts. The test does not
inspect the plugin's private point array or infer leak freedom from a
single threshold. Continuous checks allow up to 2400 updates, and the
separate window-close test allows up to 1000 cycles.

Each output folder under `target/plugin-baseline/monitor-compare.*` contains
the original revision and package digest in `revision`, per-host event
logs and `native.log`. The runner writes `stress.json` after checking
the requested round count, fresh samples, delayed replies and resource
counts. Recompute with `python3 -B app/src/shell/plugin_settings_tests/source_monitor/stress_report.py OUTPUT_FOLDER`.
Run `python3 -B app/src/shell/plugin_settings_tests/source_monitor/test_stress_report.py`
to check the report against synthetic data. This covers the first round
that permits a late slope, stable and growing series, missing or stale
updates, and leftover resources after closure.

For 100 or more rounds, exclude the first 20 rounds, compare the first
and last ten post-warmup samples by median, and inspect the trend across
all post-warmup samples. Values are bytes except for counts. Footprint
and its peak come from the OS. Allocated and reserved bytes come from
the process allocator. Values apply to the test window and isolated
profile, separate from a production window with hardware rendering.

The notification check guards against a specific failure where closing the
receiver left its sender in the global list until the next toast. With no
toasts, three snapshots showed 15, 33 and 50 old notification channels
alongside the active one. After cleanup on release, the corresponding
three snapshots showed just the active channel. Run the independent
`closing_one_window_removes_its_listener_without_waiting_for_a_toast` test to
verify that a second subscriber can still receive the next notification.

### Checking queued redraws separately

Test windows lack the platform frame loop. The continuous replay advances
the simulated clock and delivers a frame before sampling. A redraw may
start another poll. The runner waits again within its deadline if any
connection is changing or either plot is incomplete. The report checks
that all three cached connections are idle and at least five strokes per
selected host are present. Empty-window control logs are rejected.
The application
also coalesces multiple redraws of one mounted surface while a frame is
pending. Run the GPUI test
`redraw_requests_coalesce_until_frame_delivery_and_do_not_retain_a_surface`
to check both the queue and the lifetime of its owner.

For a separate macOS allocation trace, point NETCATTY_TEST_BINARY at the
absolute path of the compiled test binary. This wrapper records only the
PID of the test launched by this run. It does not trace the application
or enable stack logging for package builds. Allow several minutes and
about 50 MB of compressed output. Use the ordinary run above for memory
measurements.

```bash
(
  set -euo pipefail
  unset NETCATTY_MONITOR_LEAKS
  mkdir -p "$PWD/target/plugin-baseline"
  out=$(mktemp -d "$PWD/target/plugin-baseline/monitor-trace.XXXXXXXX")
  echo "$out"
  printf '#!/bin/bash\nset -eu\n' > "$out/run.sh"
  printf 'folder=%q\nbinary=%q\n' "$out" "$NETCATTY_TEST_BINARY" >> "$out/run.sh"
  cat >> "$out/run.sh" <<'WRAPPER'
if [[ "$1" == --exact ]]; then
  echo "$$" > "$folder/test.pid"
  export MallocStackLogging=lite
fi
exec "$binary" "$@"
WRAPPER
  chmod u+x "$out/run.sh"
  NETCATTY_TEST_BINARY="$out/run.sh" NETCATTY_MONITOR_SOAK=125 NETCATTY_MONITOR_CYCLES=2 \
    python3 -B app/src/shell/plugin_settings_tests/source_monitor/compare.py >"$out/result.log" 2>&1 &
  runner=$!
  until test -s "$out/test.pid"; do kill -0 "$runner"; sleep 1; done
  dir=$(sed -n '1s/^Results in //p' "$out/result.log")
  pid=$(cat "$out/test.pid")
  for n in 10 52 95; do
    until grep -q "\"round\":$n," "$dir/native.log"; do kill -0 "$runner"; sleep 1; done
    kill -0 "$pid"
    malloc_history "$pid" -forkCorpse -allByCount | gzip >"$out/$n.gz"
    gzip -dc "$out/$n.gz" | awk '/^[0-9]+ calls? for / && /semantic_renderer/ && /on_next_frame/ { c += $1 } END {print c+0}'
  done
  wait "$runner"
)
```

Check the process name, tool errors and presence of allocation stacks
before interpreting a zero count. A snapshot can catch an active frame.
Look for a growing number of requests from the same surface across
snapshots. A delayed capture can span more than one poll. Each host must
advance past its own last recorded count before the next sample is accepted.

### Empty-window control on macOS

Use the same GPUI test binary and a separate private home for each run.
The control reopens just the primary window, with no plugin installed. It
checks the shell, controller and notification listener after every close.
The sample lines use phase `empty`, with zero host counters by design.
Do not feed this control into the SSH report.

```bash
(
  set -eu
  mkdir -p "$PWD/target/plugin-baseline"
  for mode in plain traced; do
    out=$(mktemp -d "$PWD/target/plugin-baseline/empty-window.XXXXXXXX")
    echo "$mode $out"
    mkdir "$out/home"
    (
      unset MallocStackLogging
      if [[ $mode == traced ]]; then export MallocStackLogging=lite; fi
      HOME="$out/home" CFFIXED_USER_HOME="$out/home" TMPDIR="$out/home" \
        NETCATTY_MONITOR_CYCLES=500 SEED=0 TZ=UTC \
        "$NETCATTY_TEST_BINARY" --ignored --test-threads=1 --nocapture \
        empty_primary_window_baseline >"$out/empty.log" 2>&1
    )
    grep -q 'test result: ok. 1 passed' "$out/empty.log"
  done
)
```

Compare medians over consecutive groups of 100 closures for `blocks` and
`allocated`. The tracing mode can itself change retention in system queues.
Do not subtract a fixed per-window cost from any plugin measurements.

## Checkboxes

Use the Monitor fleet and connection reference folders from the same
baseline run. Each folder must contain both `en` and `zh-CN` fixtures.
Pass absolute paths and a GPUI test build.

```sh
NETCATTY_VITE_NODE="$(command -v node)" bash scripts/plugin-baseline/monitor/checkbox-check.sh \
  /absolute/path/to/test-binary /absolute/path/to/monitor-reference /absolute/path/to/connection-reference
```

The command creates a fresh folder with input hashes, individual logs,
2x screenshots, Electron reference locations in `checkbox-sources.json`
and two comparison reports. It runs the original Monitor widget picker and
Database Neo4j read-only option with offline data. No connection is made.
Each plugin runs eight cases covering English and Chinese, 760 and 1100
widths, and light and dark themes.

Both replays click the first box, move focus with Tab and Shift-Tab, hold
and release Space twice and click the associated label. The native run
also dismisses and reopens each form. Monitor must retain its widget choice.
Database must discard the unsaved connection. After dismissal the previous
checkbox focus handle must expire and the pointer must be free. The test
then verifies view teardown.

`checkbox-pixels.json` checks seven Monitor fields and one Database field
in both states, for 128 control comparisons and 128 restored states.
`checkbox-outlines.json` checks 16 focus profiles. It counts changed pixels
outside the reference bounds for the same state under pointer and keyboard
input. A 2% area allowance covers subpixel alignment and curved corners.
Each side's central eight-pixel strip, including the gap, must match exactly
after alignment to the checked square. The independent edge check allows one
physical pixel of translation. These local comparisons cover the controls only.

For an extra macOS exit check, use the printed output directory as `out`
and the same test binary as `binary`. Use fresh folders for the leak runs
so the comparison screenshots remain intact.

```sh
for plugin in monitor database; do
  fleet=0
  if [ "$plugin" = monitor ]; then fleet=1; fi
  dest=$(mktemp -d "$out/leaks-$plugin.XXXXXXXX")
  NETCATTY_BASELINE_PLUGIN="$plugin" NETCATTY_BASELINE_FLEET="$fleet" \
    NETCATTY_BASELINE_WIDTH=760 NETCATTY_BASELINE_THEME=dark NETCATTY_BASELINE_LOCALE=zh-CN \
    NETCATTY_BASELINE_EPOCH_MS=1797681600000 NETCATTY_SOURCE_PACKAGES="$out" \
    NETCATTY_BASELINE_OUT="$dest" TZ=UTC SEED=0 /usr/bin/leaks --atExit -- \
    "$binary" --ignored original_checkbox_flow --nocapture --test-threads=1 >"$dest/test.log" 2>&1
  grep -E 'test result|closed checkbox|total leaked bytes' "$dest/test.log"
done
```

## Wallboard keyboard activation

Reuse the offline `monitor.ncpkg` from the Checkboxes run above. Pass the
Monitor reference root containing both languages. Production profiles and
the system keyboard are never used.

```sh
NETCATTY_VITE_NODE="$(command -v node)" bash scripts/plugin-baseline/monitor/wall-keys-check.sh \
  /absolute/path/to/test-binary /absolute/path/to/monitor-reference /absolute/path/to/monitor.ncpkg
```

The Electron probe clicks the active Wallboard tab, advances 12 Tab stops
to the first tile body, and checks that Enter and Space each deliver the
key pair without a synthesized click. The original plugin subscribes to
keydown and click on these tiles. GPUI sends only subscribed events, so
each key must yield one action on press and none on release. Both halves
are dispatched in one turn to cover fast taps before the view changes.

Each key runs in a fresh headless window for both languages, both widths
and both themes. The 16 run folders contain the focused wallboard and
opened host detail images plus the per-key counts. Every run checks that
the removed tile loses its focus handle and the closed view is released.

## Widget menu resize and button timing

Use the same inputs as the wallboard replay.

```sh
NETCATTY_VITE_NODE="$(command -v node)" bash scripts/plugin-baseline/monitor/widget-resize-check.sh \
  /absolute/path/to/test-binary /absolute/path/to/monitor-reference /absolute/path/to/monitor.ncpkg
```

An independent pair of buttons checks that Enter activates on press and
Space on release. Both a button with only a click listener and one whose
parent observes the keys must activate once. The Electron probe observes
bubbling in the real host surface. The native test uses the subscriptions
sent to the target button by the SDK.

Each Monitor replay keeps the original Widgets menu mounted as the window
shrinks from 1100 to 760 and grows back to 1100. Both languages and themes
check focus, clicks on the moved rows, keyboard toggles and Escape. The
Electron run uses the original offline snapshot and checks outgoing events.
The GPUI run also checks plugin state, releases the old checkbox when the
menu closes, and reopens the menu with each key. The test profiles never
use a saved host or the desktop keyboard.

## Alert form keyboard navigation

Use a test binary with the fleet replay and the Monitor reference containing both languages.
Run each width in a separate output directory. Both checks default to 760 if no width is set.

```sh
for width in 760 1100; do
  NETCATTY_BASELINE_WIDTH="$width" bash scripts/plugin-baseline/monitor/alert-focus-check.sh "$TEST_BINARY" "$REFERENCE"
  NETCATTY_BASELINE_WIDTH="$width" bash scripts/plugin-baseline/monitor/alert-rules-check.sh "$TEST_BINARY" "$REFERENCE"
done
```

In both narrow English views the last tab starts outside the visible strip.
The focus check moves it into view with a horizontal wheel. The Electron fixture
checks the actual click target before loading the next saved page. GPUI clicks
the rendered tab and waits for the live form. The other native cases can click
the tab directly. Each case clicks the first numeric field and traverses all
19 fields forward and back. It compares 37 focus positions and values in English and Chinese in both
themes. The narrow native view must scroll to reach the last field. The wide view
can already show it. Both must keep every focused field visible and release all
inputs and focus handles after closing. See [the rules check](alert-rules.md)
for editing, saving and reopening the form.

## Original dialog composition and keyboard focus

Run from the GPUI repository with two plain source preview packages and
the two reference roots containing en and zh-CN. Use a Metal build with
native_plugin_viewport enabled. All profiles and screenshots go into a
fresh ime-check directory.

```sh
bash scripts/plugin-baseline/monitor/ime-check.sh "$TEST_BINARY" "$SOURCE_PACKAGES" "$FLEET_REF" "$CONNECTION_REF"
```

The Electron reference uses the original dialog trees, Chromium input
events and the original styles. The GPUI replay opens the original source
packages and drives the composition callbacks in a test window. Neither
run opens a system candidate chooser or connects to an external host.
The 16 pairs cover Monitor and the Neo4j connection form at both widths,
in both languages and themes. The replay checks cancellation, raw Escape
and Enter during composition, confirmation, a mouse focus change, late
notifications and release on closing. The database form scrolls 64px.
The comparison measures field and caret positions and samples the top
edge of the connection name before and after moving focus. The report
is ime-comparison.json. To repeat only the comparison, run the sibling
Electron executable on ime-compare.cjs with the ime-check directory.

The fleet comparison separately checks all seven widget boxes at 2x.
Each side of each box must match the reference exactly. These local
assertions leave unrelated page comparison failures visible.

## Native macOS host picker

Run `bash scripts/plugin-baseline/monitor/native-picker.sh` on macOS with the
SDK dependencies installed and a graphical login. Set `NETCATTY_HOST_ROOT`
to the Electron project root if needed. The script builds the pinned Monitor
source in a temporary directory. To reuse a freshly built UI test executable,
set `NETCATTY_PICKER_BINARY` to the absolute path of `verify_plugin_picker`.

The hidden AppKit window runs the GPUI shell with disposable profile, home
and temp directories. Only this process receives GPUI clicks and text input.
The host list is synthetic and host execution is denied. Check the localized
button count and disabled state at 0, 50 and 51 hosts. Check tag filtering,
selection across a search, cancellation, reopening, saving exactly two
opaque references and releasing the picker input and plugin view. The
test does not exercise physical mouse events or OS-level focus changes.

### Concurrent settings replay

Run the ignored GPUI test binary with temporary profiles. Set `ORIGINAL` to the directory containing the pinned Monitor package and `REPAIRED` to the output directory from `build-repaired.sh`.

```sh
test_name=shell::plugin_settings_tests::source_monitor::original_monitor_host_cards_pin_restore_and_remove
for mode in original repaired denied; do
  packages="$REPAIRED"
  if [ "$mode" = original ]; then packages="$ORIGINAL"; fi
  NETCATTY_SOURCE_PACKAGES="$packages" NETCATTY_MONITOR_STORAGE_CONFLICT="$mode" \
    "$TEST_BINARY" --ignored --exact --nocapture --test-threads=1 "$test_name" || exit 1
done
```

The fixture changes a saved panel name behind an open page. The original case passes when it reproduces the lost update. The repaired cases require recovery from the saved state. On retry, the ask policy permits removal of the binding without approving a host command. The deny policy must leave the grant unchanged and display a warning. No real SSH target is used.

### Short storage contention during panel changes

Use the original package and test binary from the previous section.

```sh
NETCATTY_SOURCE_PACKAGES="$ORIGINAL" NETCATTY_PANEL_CONTENTION=1 NETCATTY_PANEL_ROUNDS=5 \
  "$TEST_BINARY" --ignored --exact --nocapture --test-threads=1 \
  shell::plugin_settings_tests::source_monitor::original_monitor_empty_panel_lifecycle
```

A second descriptor holds the disposable profile's storage lock for 100 ms
when switching from Night shift to Default Fleet. Check both the visible
selection and the persisted active ID against the panel list. Repeat editing,
closing, reopening, duplicating and deleting. This covers a short lock
collision. It does not resolve conflicting changes from stale panel snapshots.

To also check restoration with a pending writer, add
`NETCATTY_PANEL_READ_CONTENTION=1` to the same command. This holds the
lock while reopening the page after disabling the plugin. The
original package must display the saved name and description before the
writer releases its lock. Confirm the active ID and both panels on disk.

For the independent Database process check on macOS or Linux, run

```sh
NETCATTY_SOURCE_PACKAGES="$ORIGINAL" NETCATTY_TEST_BINARY="$TEST_BINARY" \
  python3 -B scripts/plugin-baseline/db/sqlite-file.py --restore-only
```

The parent holds the storage lock while a new GPUI process opens the
saved connection list. The first connection attempt writes refreshed
metadata and must report a storage error without changing the stored bytes.
After release, retry in the same window and verify the SQL draft, retained
binding, normal reopening and moving the file. Each read sees one complete published
file. A series of separate calls can see different commits.

### Repeated host selection and failed additions

With the same variables as above, run each mode in a separate process.

```sh
NETCATTY_SOURCE_PACKAGES="$ORIGINAL" NETCATTY_MONITOR_RESELECT=original \
  "$TEST_BINARY" --ignored --exact --nocapture "$test_name"
NETCATTY_SOURCE_PACKAGES="$REPAIRED" NETCATTY_MONITOR_RESELECT=repaired \
  "$TEST_BINARY" --ignored --exact --nocapture "$test_name"
NETCATTY_SOURCE_PACKAGES="$REPAIRED" NETCATTY_MONITOR_RESELECT=external \
  "$TEST_BINARY" --ignored --exact --nocapture "$test_name"
for mode in ask deny; do
  NETCATTY_SOURCE_PACKAGES="$REPAIRED" NETCATTY_MONITOR_ADD_CONFLICT="$mode" \
    "$TEST_BINARY" --ignored --exact --nocapture "$test_name" || exit 1
done
```

The repeated selection test renames the fixture without changing its endpoint, then selects it again. The original package reproduces duplicate entries. The repaired case requires one pinned entry, an unchanged grant file and a working connection review after restart. During the failed addition test, a competing panel edit precedes approval. Check that the panel survives and count remaining grants under each permission policy.


The external case changes the issuance counter in the temporary bindings file before reselecting the pinned fixture. The failed approval must leave the external bytes unchanged. Reload saved settings, approve again and verify the renamed host and connection review. The transport test `stale_picker_cannot_restore_revoked_grants_or_discard_new_ones` separately exercises replacement and deletion using independent binding registries.

### Two mounted workbenches in one worker

Use the repaired release package for these tests. The pinned original package
can still run the two late-reply tests with the narrower filter
`late_disk_reply_cannot_start_a_probe`.

```sh
NETCATTY_SOURCE_PACKAGES="$REPAIRED" cargo test --offline --locked \
  -p netcatty-transport --lib plugin_host::host_view::monitor_polling_tests:: \
  -- --ignored --nocapture --test-threads=1
```

Both sibling tests open two Monitor instances through the real QuickJS worker.
The first saves and samples a host before the second selects it again. The
overlap case holds the first approval until the second view has responded.
Expect two approvals for sequential selection and one for overlap. The tests
check the original binding on the next sample, the preserved grant file and
the saved host reference. The picker response and SSH output are fixtures.

### Restoring host access across local package upgrades

Run `NETCATTY_UPGRADE_CHECKS=1 bash scripts/plugin-baseline/build-repaired.sh` from the GPUI root with the original package directory in `NETCATTY_ORIGINAL_PACKAGES`, the Electron SDK checkout in `NETCATTY_HOST_ROOT`, and the GPUI test binary in `NETCATTY_TEST_BINARY`. The harness builds temporary versions and uses fresh profiles.

- `settings_local_pair_transition` imports both original packages from Settings, enables both, upgrades and rolls back each one, and checks the two workbenches. The [local replay instructions](../LOCAL-UPGRADE.md) describe the exact package pairs retained in `upgrade/` after successful checks.
- `monitor_package_transition` exercises a single binding referenced by two panels, including cancellation, rollback, and re-selection.
- `monitor_ambiguous_transition` selects two different vault records with identical connection metadata through the original picker. The fixture separates the cards into two panels while the worker is stopped. After upgrade, the duplicate warning must appear before any new grant is requested. Removing the second card permits recovery of the pinned one. The test cancels the terminal review.
- Run both concurrent settings replay modes above to confirm that missing permission to revoke an active binding still produces a warning. The duplicate preflight only blocks a selection when no visible entry can be matched uniquely. It cannot guarantee that a user will select the correct record in a mixed panel.
- `monitor_mixed_transition` covers a panel containing both a unique record and a duplicate. Confirming them together must cancel the entire batch, including the valid item. Retrying the unique item alone preserves both older references and the pinned card across a restart.
- `monitor_legacy_group_transition` repeats the mixed case with the optional group omitted for both visible records. The duplicate on another panel retains an empty group. The picker must reject the mixed selection before granting access and accept only the unique host on retry.
- `monitor_incomplete_transition` removes the port from one saved entry while the worker is stopped. A mixed selection must leave all grants and storage unchanged. The complete entry can be restored on its own. Reopening the panel must preserve the incomplete record and display a warning without issuing another grant.

### Checking saved host access before sampling

The repaired build runs `binding-retry.mjs` with the SDK directory, the prepared Monitor checkout and `fixed`. Run the same check with `original` against a checkout prepared through `incomplete-host.patch` to reproduce the previous behavior. This React test uses JSDOM and a simulated vault. No command or network probe leaves the process.

- Delay lookup, reject it and then return a partial result. No saved host should run until it has one matching available binding. The next retry must request only the unresolved ID. Revoked or malformed IDs require separate reauthorization.
- Load 101 saved hosts. Fail the first 100 and return an extra out-of-batch record in the second response. Retry the failed batch with duplicate and missing results. Only unique matches within each requested batch may start sampling.

The GPUI upgrade suite also runs `monitor_binding_retry` against the repaired package. To run it independently, point `NETCATTY_SOURCE_PACKAGES` to a directory containing the repaired Monitor 0.2.6 package and use the UI test binary.

```sh
"$NETCATTY_TEST_BINARY" --ignored --exact shell::plugin_settings_tests::source_monitor::monitor_binding_retry --nocapture --test-threads=1
```

This test selects and pins a fixture host, disables the package and injects two failed binding lookups in that test app only. Each failure must keep the Retry button available and prevent Terminal from opening a review. After the second retry the real binding lookup must lead to a review for the original host. The test cancels it, disables and enables the package again, then checks the pin and unchanged grant file. The fixture never approves a terminal connection.

### Optional GPUI picker constraint

For durable selections only, `vault.selectHosts` accepts `expectedHostMetadata` alongside the existing optional `reuseHostBindingTokens`. Provide 1–128 distinct records. Each record must have exactly the following six fields.

```json
{"label":"Web", "hostname":"web.invalid", "port":22, "protocol":"ssh", "username":"demo", "group":""}
```

Use the displayed label (trimmed, falling back to the trimmed hostname), an integer port from 1 through 65535, one of `ssh`, `vnc`, `rdp`, and the exact hostname, username and group. Strings have a 1024-byte limit and cannot contain NUL. Use the empty string for an ungrouped host. The hostname must be nonempty. Extra fields, including IDs or credentials, are rejected.

The picker still requires explicit approval. The host checks only the selected records. Each must match one distinct expected record before the host issues or reuses any handle. A mismatch returns `{cancelled:true, reason:"selectionMismatch", hosts:[], groups:[]}`. Ordinary cancellation carries no mismatch reason. This constraint cannot verify physical machine identity. It is a GPUI extension and does not change the pinned Electron SDK. Keep checking the returned records in the plugin as well.

### Quick actions during sampling

With `NETCATTY_UPGRADE_CHECKS=1`, the upgrade suite also builds a separate Monitor fixture with an 800 ms delay before the initial sample. The ambiguous-host test presses Terminal after reauthorization, waits for Retry to appear, and releases at the original position. It checks the requested host and operation and cancels the connection review. The ordinary repaired package and the normal upgrade keep the original sampling schedule.

For the macOS SSH replay, prepare a directory containing the repaired `monitor.ncpkg` and the matching patched source under `monitor/`. Use the host checkout with the SSH fixture dependencies installed.

```bash
NETCATTY_MONITOR_CARD_CHECKS=1 NETCATTY_MONITOR_EXPORT_CHECKS=1 \
  node scripts/plugin-baseline/monitor/live-macos.mjs \
  "$NETCATTY_HOST_ROOT" "$NETCATTY_SOURCE_PACKAGES" "$NETCATTY_TEST_BINARY"
```

The card check compares hit targets for Terminal, SFTP and Inspect on disconnect and automatic recovery. It holds Inspect across recovery and returns from host details. It does not open a terminal or an SFTP session. For a negative control, enable only the card check on the original package. The original card shifts when Retry appears.

To exercise an approved session instead of Inspect, run the same repaired replay once with `NETCATTY_MONITOR_CARD_CHECKS=terminal` and once with `NETCATTY_MONITOR_CARD_CHECKS=sftp`. In each run the test holds that button while disconnected, releases after recovery and approves only the expected mode for `test-ssh`. The loopback server offers a fixed echo or an in-memory directory. The terminal fixture rejects the two known native startup probes by digest without running them. An interactive login can leave a second idle transport. The replay checks for no active leases or pending dials and waits for all idle transports and accepted sockets to close. This does not cover an external shell, remote file transfer or persistent credentials.
