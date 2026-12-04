import test from "node:test";
import assert from "node:assert/strict";

import { writeTerminalKeyInput, type TerminalKeyInputTarget } from "./terminalKeyInput";

function target(overrides: Partial<TerminalKeyInputTarget> = {}) {
  const session: string[] = [];
  const sensitive: boolean[] = [];
  const screen: string[] = [];
  let notified = 0;
  const t: TerminalKeyInputTarget = {
    writeToSession: (data, isSensitive) => { session.push(data); sensitive.push(isSensitive); },
    writeToTerminal: (data) => screen.push(data),
    notifyUserInput: () => { notified += 1; },
    ...overrides,
  };
  const send = (...keys: string[]) => keys.forEach((key) => writeTerminalKeyInput(key, t));
  return { send, session, sensitive, screen, notified: () => notified };
}

test("ssh: bytes go straight to the session with the host backspace mapping", () => {
  const plain = target({ protocol: "ssh" });
  plain.send("yex", "\x7f", "s", "\r");
  assert.deepEqual(plain.session, ["yex", "\x7f", "s", "\r"]);
  assert.deepEqual(plain.screen, []);
  const ctrlH = target({ protocol: "ssh", backspaceBehavior: "ctrl-h" });
  ctrlH.send("\x7f");
  assert.deepEqual(ctrlH.session, ["\x08"]);
});

test("serial line mode buffers until Enter and edits the local line", () => {
  const buffer = { current: "" };
  const line = target({ protocol: "serial", serialLineMode: true, serialLineBuffer: buffer, serialLocalEcho: true });
  line.send("yex", "\x7f", "s");
  assert.deepEqual(line.session, [], "nothing reaches the device before Enter");
  assert.equal(buffer.current, "yes");
  assert.equal(line.notified(), 3, "buffered keys still count as someone taking over");
  line.send("\r");
  assert.deepEqual(line.session, ["yes\r"]);
  assert.equal(buffer.current, "");
  assert.deepEqual(line.screen, ["yex", "\b \b", "s", "\r\n"]);
});

test("serial and telnet local echo show what was typed", () => {
  const serial = target({ protocol: "serial", serialLocalEcho: true });
  serial.send("ok", "\r");
  assert.deepEqual(serial.session, ["ok", "\r"]);
  assert.deepEqual(serial.screen, ["ok", "\r\n"]);
  const telnet = target({ protocol: "telnet", telnetLocalEcho: true });
  telnet.send("ok", "\x1b[B");
  assert.deepEqual(telnet.screen, ["ok"], "escape sequences are not echoed");
  const noEcho = target({ protocol: "telnet", telnetLocalEcho: false });
  noEcho.send("ok");
  assert.deepEqual(noEcho.screen, []);
});

test("keys typed at a password prompt are sensitive; Enter ends the prompt", () => {
  const passwordPrompt = { current: true };
  const ssh = target({ protocol: "ssh", passwordPrompt });
  ssh.send("hunter2", "\r", "ls");
  assert.deepEqual(ssh.session, ["hunter2", "\r", "ls"]);
  assert.deepEqual(ssh.sensitive, [true, true, false]);
  assert.equal(passwordPrompt.current, false);

  const linePrompt = { current: true };
  const line = target({ protocol: "serial", serialLineMode: true, serialLineBuffer: { current: "" }, passwordPrompt: linePrompt });
  line.send("pw", "\r");
  assert.deepEqual(line.session, ["pw\r"]);
  assert.deepEqual(line.sensitive, [true], "the buffered line is sent as sensitive");
});
