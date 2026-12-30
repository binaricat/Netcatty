# OSC 133 readiness parity with Electron #4944

Electron PR [#4944](https://github.com/binaricat/Netcatty/pull/4944) fixes two separate issues. They do not map to the same native implementation.

## A-only prompts and long output

Electron tracked the offset of OSC 133 A in a rolling 4 KiB text tail. The native terminal instead consumes complete OSC markers through VTE and evaluates the live grid/cursor. Its A-only fallback still requires a recognized prompt; it has no retained-tail offset to evict. The `osc133_a_only_survives_long_output_and_retains_guards` regression checks more than 4 KiB of output, split and coalesced byte delivery, consecutive recognized prompts, pending input, sensitive challenges and alternate-screen mode. It does not weaken the gate.

## Local nested-shell foreground changes

Electron now scopes the OSC lifecycle to a verified Linux foreground interactive process group. Native local context/visible-command injection deliberately requires the **original** PTY child PID to own the foreground process group (`LocalPtyTransport::shell_foreground`), both at readiness and immediately before queued command writes. Do not substitute a generic “interactive shell” test for this ownership check.

There is nevertheless a conservative false-negative when a nested shell emits a busy marker before exiting to a plain outer shell. A disposable local PTY test on macOS, with non-login Bash processes, temporary HOME and synthetic prompts, observed:

1. Outer Bash owns the foreground group, shows `audit@local:~$ `, and emits no OSC marker.
2. An interactive nested Bash takes the foreground group and emits OSC 133 A/B.
3. Nested shell emits OSC 133 C/D then exits; the kernel reports the original outer group in foreground again. The visible outer prompt returns, but without a new A.
4. The native tracker retains the busy latch. The engine regression `osc133_unmarked_outer_prompt_cannot_clear_busy_without_foreground_evidence` demonstrates this transcript stays blocked until a new recognized OSC A boundary.

This test is not a Linux, remote shell, or GPUI end-to-end foreground test. It reproduces the terminal bytes and foreground transition; the Rust regression checks the grid/parser and idle gate.

The native transport currently queues only PTY output bytes. A foreground query while reading/dequeuing them cannot attribute already buffered bytes to the process which emitted a marker. The same apparent outer prompt might have been printed by a busy program; even verifying the original group has returned does not prove that the outer shell is idle (for example, it could be executing a builtin or awaiting sensitive input). Clearing the latch merely on the current foreground reading and a prompt-shaped line could therefore weaken the existing automation gate. No production relaxation accompanies these regressions. A fresh qualifying OSC lifecycle emitted by the outer shell restores readiness; a new/reconnected session starts a new tracker. Pressing Enter alone is not a guarantee if the outer integration emits no marker.

Future nested-shell support should explicitly establish trusted foreground/session ownership at the relevant boundaries, preserve all prompt/input/credential guards, and distinguish old buffered output from new-owner output. Until then this particular UX false-negative is a documented limitation, not a reason to allow command injection while the prompt is ambiguous.
