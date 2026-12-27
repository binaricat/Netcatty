# Netcatty test lab

Run from the repository root on a disposable machine. Use synthetic data, private HOME and XDG directories, a private keyring and Xvfb for Linux UI runs. Allow only loopback. Never reuse a personal profile, cloud account, model or physical serial device.

## macOS: CSV import interrupted before vault replacement

**Preserve old snapshots. Never overwrite the primary vault or automatically adopt a temporary file.**
These two runs on `d8fe41d1` tested process termination with synthetic, credential-free hosts only.
They do not establish power-loss durability or recovery of encrypted fields, credentials or a shared desktop profile.

### Reproduce in a disposable test build

This is a manual fault-injection protocol. The macOS test `csv_rename_failure_rolls_back_and_retries_in_same_runtime`
exercises a returned rename error, where cleanup can run. A killed process cannot run that cleanup.

1. Use a fresh private directory per run, isolated HOME and TMPDIR, and the headless test binary only.
   Start with an empty snapshot in `FileVaultStore::with_device`. Supply `MemorySecretStore` to both
   `Device::new` and `VaultRuntime::open_with_store`. Never use the default profile or OS keychain.
2. Import CSV through `VaultRuntime::import_named_texts_with` with columns `Label,Hostname,Port`.
   Use Alpha twice on 127.0.0.1:42131 and Beta once on 127.0.0.1:42132. Check two saved hosts,
   retain their complete records and the primary file digest privately, then exit.
3. In the disposable source copy only, pause `FileVaultStore::write_atomic` in
   `crates/netcatty-domain/src/storage.rs` after `write_all`, successful `sync_all` and close, immediately
   before `fs::rename`. Gate the pause on the test child's phase and exact temporary vault target.
   Signal readiness over a private channel and stay blocked. Run the same CSV plus Gamma on port 42133
   in that child. Only after readiness, send SIGKILL using the spawned child's handle and verify its exit
   signal. A timeout or earlier exit is inconclusive. Never select a process by name. Discard the probe build.
4. Compare the primary bytes before and after interruption. Cold-open in a separate test process without
   importing, then retry the extended CSV in another process, repeat it and cold-open again.
   Both runs kept the original two records and IDs. Retry added only Gamma with a fresh ID distinct from
   the unpublished one. Repeat added zero. The final three records matched the saved set.

### What the lock and the leftover prove

Each run left one mode-0600 `.vault.json.tmp.<uuid>` file unchanged through retry and reopen.
It held a complete `netcatty-local-v1` snapshot, including the original hosts, uncommitted Gamma,
host IDs, labels, addresses, ports, protocol and sync timestamp. Other collections were empty.
Treat snapshots as sensitive. Keep raw files, paths, identifiers and contents out of shared logs.

In a separate contention check, the paused writer held `vault.lock`. A second locked edit waited,
then completed after the child exited without changing the leftover. This lock serializes cooperating
writers. Acquiring it does not prove who created a file, whether it was committed or whether it is disposable.
An unrelated copy matched the UUID naming pattern, permissions, timestamp and bytes. A readable primary
can still lack unpublished changes. Never bulk-delete by name, age or parse success.

### Read-only inspection and recovery limits

- Inspect only an authorized offline copy. Stop if a writer may still be active. Do not open the original
  profile in the app: initialization can create a new vault. Check primary existence separately because
  `load_snapshot` returns a default empty snapshot for a missing file. Malformed JSON failed to load.
- Leave unknown entries, symlinks and multiply linked files untouched. Do not follow links. If identity,
  provenance or file stability is uncertain, stop. The missing, malformed and valid-primary controls
  preserved both candidate copies, unrelated files, a symlink and a hard link.
- For a known synthetic candidate only, copy its bytes into a **new, empty, private** test directory
  as `vault.json` using exclusive creation. Use a fresh memory-backed device and `load_snapshot` only.
  Both copies decoded three hosts. Compare full records against the known baseline offline. A successful
  decode does not authorize restoration. Keep the source and primary unchanged; do not merge, sync or connect.

## Remote split appearance without Docker (Mac 41)

Use a disposable checkout with no `evidence/test-lab` and free loopback port 22222.
Keep the isolation above: the launcher changes the test's home and working directory,
but does not sandbox the process or isolate the OS keychain. Use a local Python
environment with AsyncSSH (tested with Python 3.9 and AsyncSSH 2.21.1).
Build in this checkout because the test embeds the path to its identity file.

```sh
bin=$(python3 scripts/dev-macos.py test --offline --print-test-binary) || exit 1
python3 scripts/test-lab/appearance-pty.py "$bin" --exact \
  shell::terminal_appearance::tests::appearance_settings_and_saved_host_remain_live_across_remote_split
```

Expect `resize` lines and one passing test. The peer simulates per-channel directories
and login PID queries, never runs shell input, and cannot replace OpenSSH integration
tests. The SCP peer only supports containerized command forwarding. The launcher
generates fresh host and client keys, closes the listener and removes the test home
and identity on test exit, including failure. After a forced kill, check that the
launcher and test have stopped before deleting only this run's `evidence/test-lab/id_ed25519`
and removing its empty directory with `rmdir`. Discard the private temporary root.

## SCP connection reuse on Linux x86_64

Use a local Docker image built from this directory's Dockerfile (`NETCATTY_TEST_SSH_IMAGE`, default `netcatty-gpui-test-host:local`). Run `cargo test --offline --locked -p netcatty-transport --test scp_reuse --no-run`, then pass the executable path printed by that build to `scripts/test-lab/scp-reuse.sh`. Do not run the ignored test directly.

The launcher checks two disposable containers for zero volumes and a loopback-only network before starting OpenSSH. It copies the test executable and its glibc libraries into the client. Two different 262403-byte payloads cross the SCP chunk boundary. Each readback must match and reuse the terminal transport. Expect one authentication, multiple channel closes, a working terminal echo after closing SCP, and one final client disconnect. This exercises the transport, not sidebar retry behavior.

### Compare AsyncSSH pipe forwarding

Pass a directory of trusted offline wheels as the second argument to the same launcher. For the Alpine Python 3.12 image, prepare an empty directory separately with `python3 -m pip download --only-binary=:all: --platform musllinux_1_2_x86_64 --python-version 312 --dest wheels asyncssh==2.24.2`. The launcher copies wheels into the isolated server only. No client rebuild is needed.

The peer uses a Python 3.11+ `TaskGroup` for binary stdin, stdout and stderr. When the child exits, it cancels pending input and drains both outputs to EOF before reporting the exit code. Forwarding errors are logged and re-raised.

Linux failure control `5f18d37e` used `process.redirect()` and a 50 ms delay after child exit. Compare the first exception stack and `connection_lost` with the OpenSSH control. The client stops on the first failed operation without retrying. A matching first payload on disk has SHA-256 `136f41d10a13c8c86a89efe72bf558f6539a30d8295114797894f97bb9dab61b`.

## Windows GUI preflight

Run `python -IB scripts/test-lab/win_gui_preflight.py` **inside the intended interactive session**, before starting the ordinary build. Exit 2 (`NOT_READY`) means stop. Exit 0 (`LOCAL_CHECKS_PASS`) covers only local observations, not permission to launch. Run the policy tests with `python -B scripts/test-lab/test_win_gui_preflight.py`.

Use an offline disposable Windows VM with no virtual NIC, shared clipboard, host folders, device redirection or personal data. Stage the build and Python offline. Sign in at the console as a dedicated local standard user `NetcattyLab`; do not use Run As inside a personal desktop. Confirm outside the guest that the NIC stays detached and no host integration or proxy can forward traffic for the app or its children. Recheck after any session or network change. No traffic is sent by this check.

The check requires the same account to own Explorer, an active default input desktop, an unfiltered standard token and only IPv4/IPv6 loopback. It deliberately rejects firewall-only setups and disconnected adapters. Optional Windows feature state is informational and can be unknown to a standard user. A running hypervisor does not establish that Sandbox or Hyper-V management is available.

### Windows Sandbox is a probe, not a standard-user guarantee

`NetcattyLab` is the default expected login, not an isolation mechanism. Use `--lab-user NAME` only for a known dedicated local account. The SID, Explorer ownership, desktop, token and network requirements still apply. Never pass a personal login to qualify a machine.

After separate approval to [enable Sandbox](https://learn.microsoft.com/en-us/windows/security/application-security/application-isolation/windows-sandbox/windows-sandbox-install) and restart if prompted, stage only trusted portable Python and `win_gui_preflight.py` in a fresh `C:\NetcattyLab\ProbeInput` without links. Open `win-gui-probe.wsb` and run `C:\ProbeInput\python.exe -IB C:\ProbeInput\win_gui_preflight.py --lab-user WDAGUtilityAccount` in the guest. Do not run the product. The single read-only input, disabled redirection and networking are requested settings, not runtime evidence. Record only the guest's synthetic report before closing, using a cropped window capture without clipboard transfer. Do not map a writable output directory.

Microsoft's [configuration reference](https://learn.microsoft.com/en-us/windows/security/application-security/application-isolation/windows-sandbox/windows-sandbox-configure-using-wsb-file) describes an administrator container account. Protected Client isolates the RDP client; it does not demote that account. The [CLI](https://learn.microsoft.com/en-us/windows/security/application-security/application-isolation/windows-sandbox/windows-sandbox-cli) offers ExistingLogin or System, not a standard-user selector. If permissions or isolation cannot be established, use a disposable offline VM instead. WARP rendering with vGPU disabled is not hardware GPU validation.

## Synthetic desktop recording

Run `python3 scripts/test-lab/verify-media.py` with `ffmpeg` and `ffprobe` on PATH and the offline Cargo cache ready. On Linux run inside the isolated lab described above. On macOS the test process runs under `sandbox-exec` with networking and Mach lookups denied. No screen or microphone is sampled.

The launcher builds offline and selects its own Cargo test artifact. Save the output with the Git revision, dirty flag, executable SHA-256, PATH tool versions and both stream reports. The recorder still prefers packaged tools when present. Four exact tests must pass, including decoding both WebMs and checking the synthetic 440 Hz tone. The test probes clips before its temporary directory is dropped. This does not verify the installed application bundle.

| Scenario | Entry point | What a pass establishes |
| --- | --- | --- |
| [OpenSSH and SFTP](ssh/README.md) | `bash scripts/test-lab/ssh/lab.sh check`, then `test` | `check` verifies the SFTP working directory. `test` compares ZIP bytes. Add the GPUI test executable and its compile-time repository root for archive conflict and replacement tests. The second path is a directory, not the ordinary app. |
| [AI mock](ai/README.md) | `python3 -I scripts/test-lab/ai/smoke.py` | Checks tool-result references and stream termination against a temporary local server, without starting GPUI. |
| [WebDAV and S3](storage/README.md) | `python3 scripts/test-lab/storage/lab.py start` | Save the returned directory for `check`, `reset` and `clean`. Anonymous denial and authenticated binary transfers do not prove atomic writes. Run `python3 scripts/test-lab/storage/race.py "$run"` only on disposable data. WsgiDAV 4.3.3 can reuse an ETag for same-second, equal-size writes and accept a stale writer. |
| [RDP](rdp/README.md) | `scripts/test-lab/rdp/lab start` | Reserve local port 23389 first. `ready` checks negotiation and TLS, not desktop input. Use `reset` to recreate and `stop` to remove the container and bridge. |
| Telnet | `remote-copy-telnet-x11.py` | Checks separate loopback sockets and input after copying a session. |
| Serial and PTY | `peer-serial-x11.py` | Uses a pseudo-terminal pair for window ownership and line editing. |
| Local SFTP panes | `peer-sftp-x11.py` | Checks independent local paths in two tabs, without a remote transfer. |

Run the X11 scripts with `python3 scripts/test-lab/<script> "$APP"` using an ordinary GPUI build. Record the commit and executable hash, setup, protocol checks, GPUI actions and remaining gaps separately. Keep credentials and private profiles out of evidence. For SSH history and tmux, the older `ssh-target.sh` below creates system accounts; use a disposable VM, not a shared workstation.

## Seeding the Electron baseline

The Electron app keeps its vault encrypted, so a same-state comparison against GPUI cannot
start from a hand-written vault file. These scripts put synthetic hosts into an **isolated**
Electron profile through the real UI, and drive one scenario end to end on both sides.

Everything here is synthetic: loopback addresses, throwaway accounts under `/tmp`, no real
profile, no production host.

## Files

| File | What it does |
| --- | --- |
| `ssh-target.sh` | Private loopback sshd with dedicated accounts, keys and homes under `/tmp`, plus a fixed `~/.bash_history` fixture and an optional tmux session fixture. `start`, `stop`, `status`, `hold`, `release`, `restore`, `tmux`. |
| `electron-cdp.mjs` | Minimal Chrome DevTools Protocol client (connect, eval, mouse, key, click-by-text, React-safe input). Loopback only. |
| `seed-electron-hosts.mjs` | Creates the hosts in an isolated Electron profile through the UI: New Host → Label / Address / Port / Username → Local Key File → Save. |
| `electron-ssh-history-states.mjs` | Seeds, connects one host, opens the terminal side panel's History, and captures a state (`rows`, `empty`, `loading`). |
| `electron-host-dialog-probe.mjs` | Diagnostic: dumps the New Host panel's fields after clicking New Host. |

## Preconditions

- Electron started with `--remote-debugging-port=<port> --remote-debugging-address=127.0.0.1`
  and `NETCATTY_ELECTRON_CDP_PORT` pointing at it. The port must stay on loopback.
- An isolated `--user-data-dir` (plus isolated `HOME` / `XDG_*`) that holds no real hosts.
- `ssh-target.sh start` already running when the spec uses `keyPath`.

## Usage

```sh
# 1. target
scripts/test-lab/ssh-target.sh start          # 127.0.0.1:23069, accounts netcattylab1..3

# 2. seed + capture one state on the Electron side
node scripts/test-lab/electron-ssh-history-states.mjs spec.json out-dir rows

# 3. same state on the GPUI side, then compare the panel region
#    (the GPUI side is driven by the batch harness in this repo's test lab, which seeds
#     vault.json directly because GPUI has no equivalent of the Electron vault encryption)
```

`spec.json` lists the hosts; each entry names the state it serves:

```json
{
  "hosts": [
    { "label": "QIS69 SSH", "state": "rows", "hostname": "127.0.0.1", "port": 23069,
      "username": "netcattylab1", "keyPath": "/tmp/netcatty-testlab-ssh/client_key" },
    { "label": "QIS69 SSH Empty", "state": "empty", "states": ["empty", "loading"],
      "hostname": "127.0.0.1", "port": 23069,
      "username": "netcattylab2", "keyPath": "/tmp/netcatty-testlab-ssh/client_key" }
  ]
}
```

Arguments may also come from `NETCATTY_TESTLAB_HOST_SPEC`, `NETCATTY_TESTLAB_OUT` and
`NETCATTY_TESTLAB_STATE`, so a harness that runs `node <script>` without arguments works.

## How the three SSH history states are produced

- **rows** – an account whose `~/.bash_history` holds the five line fixture.
- **empty** – an account with an empty history; the panel shows the empty state.
- **loading** – taken on the **empty** account. With rows on screen a refresh only spins the
  icon, so the loading placeholder needs an empty panel: connect, open History, then
  `ssh-target.sh hold <user>` swaps the history file for a FIFO with no writer and a refresh
  keeps the `tail -n` read open, which holds the panel in its loading state. `release <user>`
  writes the fixture into the FIFO and the panel returns to rows; `restore <user>` puts the
  original file back so the next connection is not stalled.

## Tmux session fixture

The System panel's Tmux tab needs a real session on the target, and `ssh-target.sh` can create one:

```sh
# at start, for the listed accounts
NETCATTY_TESTLAB_SSH_TMUX_USERS="netcattylab1" scripts/test-lab/ssh-target.sh start

# or on a target that is already running; this recreates the session
scripts/test-lab/ssh-target.sh tmux netcattylab1
```

- The fixture is one detached session, `netcatty-lab` (`NETCATTY_TESTLAB_SSH_TMUX_SESSION` renames it), with two windows, `shell` and `logs`. The panel then shows 1 session, 2 windows, detached.
- It is **off by default**: without `NETCATTY_TESTLAB_SSH_TMUX_USERS` nothing changes and no tmux process is started.
- `tmux` has to be installed on the host; otherwise the script prints a warning and keeps going.
- The server pid is recorded in `$ROOT/tmux-<user>.pid`. `stop` kills that pid after checking it is still the account's tmux process, removes `/tmp/tmux-<uid>` and deletes the accounts.
- Recreating kills only the fixture session (`tmux kill-session`), never other sessions on the target. The server exits when its last session goes, so the recorded pid changes between recreations.
- Check it with:

```sh
ssh -i /tmp/netcatty-testlab-ssh/client_key -p 23069 -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null netcattylab1@127.0.0.1 \
    'tmux ls; tmux list-windows -a -F "#{session_name}:#{window_index}:#{window_name}"'
```

## Pitfalls this entry already handles

- **New Host is an aside panel**, not a dialog: the panel root is
  `[data-section="host-details-panel"]` and its save control is the footer's `Save`.
- **Secondary windows**: the app also opens `#/tray` and `#/settings` pages. `connect()`
  attaches to the page whose URL has no fragment, otherwise a script silently drives the
  settings window (980×720) instead of the main one (1400×900).
- **Clicking a host row connects**; there is no separate Connect step to wait for. The host
  key dialog is accepted through its `Add and continue` button.
- **The credential popover** does not always open on the first click of a freshly mounted
  panel; the seeder waits for a stable rect, retries the real click, and only then falls back
  to a DOM click.
- **No credential is stored**: the host references a key file path (Local Key File), and the
  login method stays Automatic. An isolated profile without a Secret Service cannot decrypt
  saved credentials, and importing a reference key makes the app open its Settings window.
- **Locked accounts**: `useradd` leaves an account password-locked, and sshd refuses even
  public-key auth (`User ... not allowed because account is locked`). The target script runs
  `usermod -p '*'`.
- **GPUI's AT-SPI tree exposes names without extents**, so a control cannot be located by
  name there; the GPUI side clicks host cards and the host key button by position (the
  button is found as the primary-coloured block in the lower half of the centred dialog).
- **Recreating the tmux fixture kills the session, not the server.** `tmux kill-server`
  followed by `tmux new-session` in the same command made the new server exit with
  `server exited unexpectedly`; `tmux kill-session -t <name>` does not.
