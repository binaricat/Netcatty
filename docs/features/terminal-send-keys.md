# Send keystrokes to a terminal (`terminal_send_keys`)

Lets an AI agent press keys in a live terminal session: answer a `[Y/n]` prompt from
`apt` or `dpkg`, move through a menu or TUI dialog, scroll a pager (`less`, `man`), or
interrupt a running program with Ctrl+C. The keys reach the terminal exactly as if the
user typed them.

It is available to MCP clients only (managed agents and External MCP over stdio or
HTTP). It is not offered to the built-in Catty agent, the global agent, the Skills CLI,
or plugin-delegated agents.

## Setting

**Settings → AI → Safety → Allow AI to send keystrokes**, off by default and stored
on this device only (not cloud-synced).

- **Off:** the tool is not registered on any MCP server, `load_netcatty_tools` cannot
  load it, and the main process rejects `netcatty/sendKeys` before approval.
- **On:** the tool is a core MCP tool (listed without loading a toolset).
  External clients see it appear or disappear within about two seconds via
  `notifications/tools/list_changed`. Managed agents read the setting when their MCP
  server starts; mid-chat changes are still enforced by the main process.

The setting deliberately bypasses the shell-readiness check and the command
blocklist: the keys can type into password prompts, run commands at an idle shell and
stop running jobs. The permission mode still applies: observer refuses, auto runs it,
and confirm asks before **every** call. Like `terminal_execute_bulk`, the capability
sets `policy.requiresFreshApproval`: a remembered grant would mean "any keys in any
session", so "always allow", "allow host" and "allow for this session" are never
offered for it and never satisfy it.

## Input

```json
{
  "sessionId": "s-1",
  "actions": [
    { "type": "type", "text": "y" },
    { "type": "key", "key": "Enter" },
    { "type": "key", "key": "Down", "repeat": 2 },
    { "type": "wait", "ms": 300 }
  ],
  "waitFor": ["[Y/n]", "$ "],
  "quietMs": 2000,
  "timeoutMs": 30000
}
```

| Field | Type | Notes |
|---|---|---|
| `sessionId` | string | Required. Never inferred from the scope, so the approval card always names the terminal. |
| `actions` | object[] | 1–32 actions, run strictly in order. A JSON array string is also accepted. |
| `waitFor` | string[] | Return when any string is on a new cursor line or newly on screen (whole changed screen in a full-screen program). Plain text, case-sensitive, never regex. |
| `quietMs` | number | Or return when the screen has not changed for this long (min 200). |
| `timeoutMs` | number | Maximum wait for `waitFor`/`quietMs`. Default 10000, max 30000. |
| `keyDelayMs` | number | Pause between actions. Default 0 (20 on serial sessions), max 500. |

Actions use the same shapes as `remote_desktop_act`:

- **`{"type":"type","text":"yes"}`**: typed exactly, case kept. Newlines become Enter.
  At most 4096 characters per call.
- **`{"type":"key","key":"Enter","repeat":2}`**: one key or chord, parsed by the same
  `parseKeyChord` as `remote_desktop_act`, so names are case-insensitive with the usual
  aliases (`Esc`/`Escape`, `Up`/`ArrowUp`, `PgDn`, `Return`). Supported in a terminal:
  Enter, Tab, Esc, Backspace, Space, arrows, Home, End, PageUp, PageDown, Insert,
  Delete, F1–F12, single characters, and Ctrl/Alt/Shift combinations (`Ctrl+C`,
  `Shift+Tab`, `Ctrl+Up`, `Alt+x`). Keys with no terminal meaning (PrintScreen,
  CapsLock, Win alone) are rejected. `repeat` is 1–50.
- **`{"type":"wait","ms":300}`**: fixed pause, at most 3000 ms each and 10000 ms per call.

All actions are validated before the first key is sent, so a bad action never leaves a
half-typed answer; errors name the action (`Action #2: ...`). Waits plus `keyDelayMs`
pacing are capped at 15 s per call.

Keys are delivered by the renderer that owns the terminal. Arrows follow the
program's application-cursor mode at the moment each key is sent (htop, whiptail,
vim; a program started earlier in the same call counts), Backspace follows the host's
backspace setting, and Ctrl+C has the keyboard interrupt's effects (stale output is
dropped, the pending line is cleared). When the program has turned on the Kitty
keyboard protocol (and it is enabled in Settings), keys and typed text are encoded
for it exactly as the keyboard would send them, including Ctrl+C. Windows ConPTY's
win32-input-mode keeps the legacy bytes, which ConPTY still parses. Keys are sent as user input: they disarm the
post-Ctrl+C output gate, take over telnet/serial auto-login, and are marked sensitive
at a password prompt so session logs skip them. They get the keyboard's transport
handling (serial line mode buffers until Enter, serial/telnet local echo, a Backspace
that erases a whole multi-byte character on byte-oriented serial devices) but none of
its user-only effects: no broadcast to other terminals, no command history, no sudo
autofill.

### Waiting for the result

Without `waitFor` or `quietMs` the screen is read 400 ms after the last action.

With them, the screen is polled every 250 ms until one condition holds:

- **`waitFor` matched**: a program waiting for input has the cursor on its prompt, so
  a string on the cursor line matches once the cursor has left the line it was on
  before the keys. The prompt that was just answered never matches, even on a slow
  link where its echo arrives late. A string also matches when it appears more times
  on the screen than before the keys were sent (plus in the typed text, whose echo is
  not new output), which catches output that already scrolled past the cursor. In a
  full-screen program (alternate screen) the whole screen is checked, but only once
  it differs from the screen before the keys.
- **screen quiet** for `quietMs`, which catches any prompt or the end of a job when
  the next prompt's text is unknown.
- **timeout** (`timeoutMs`), or the chat was stopped. Neither is an error: the keys
  were sent, and the current screen is returned.

## Refusals

Besides scope, connection and remote-desktop (VNC/RDP) checks, the call is refused
while:

- a `terminal_execute` runs on the session (its output parsing would be corrupted;
  keys may be sent to `terminal_start` jobs);
- a command (single or bulk) on the session is awaiting approval or still starting
  (it would begin mid-send once allowed; send keys after it has started);
- a ZMODEM/YMODEM transfer runs on the session (terminal input is blocked);
- another `terminal_send_keys` call runs on the same session (parallel calls must
  not interleave keys).

The other way round, while a send runs no command can start on that session:
`terminal_execute`, `terminal_start`, the bulk tools and Catty's commands are refused
until it ends.

While actions are being sent, a real keypress (including Ctrl+C and app shortcuts) or a
paste (keyboard, context menu or middle click) by the user in that terminal stops the
remaining actions and returns `USER_PREEMPTED` with the number of keys already sent.
Pressing only a modifier (Shift, Ctrl, Alt, Meta) does not, nor do automatic terminal
replies or mouse reports. Stopping the chat drops the remaining actions too and returns
`CANCELLED` with the number of keys already sent. Both are checked before every key
and after every wait.

A hidden tab whose terminal was hibernated is woken first, as for snippets, and stays
awake until the last key is sent.

## Output

```
Sent: "y" Enter
Wait: matched "[Y/n]"
Screen:
After this operation, 412 MB of additional disk space will be used.
Do you want to continue? [Y/n]
```

`Sent:` echoes how the actions were read (quoted = typed text, `Down×2` = repeated
key, `wait300ms`). `Wait:` is `matched "..."`, `screen quiet`, `timed out` or
`stopped`. The screen is the visible viewport with trailing blank rows trimmed. It
goes through the same External MCP and managed-chat privacy redaction as
`terminal_read_context`.
