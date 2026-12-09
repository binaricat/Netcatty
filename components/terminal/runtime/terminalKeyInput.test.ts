import test from "node:test";
import assert from "node:assert/strict";

import { encodeTerminalKey, type TerminalKeyStep } from "../../../domain/terminalKeyCodec";
import {
  createKittyKeyboardModeState,
  encodeKittyCompositionText,
  encodeKittyKeyEvent,
  pushKittyKeyboardModeFlags,
} from "./kittyKeyboardProtocol";
import {
  encodeKeyInputForKitty,
  writeTerminalKeyInput,
  type KittyKeyEncoder,
  type TerminalKeyInput,
  type TerminalKeyInputTarget,
} from "./terminalKeyInput";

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
  const send = (...keys: string[]) => keys.forEach((key) => writeTerminalKeyInput({ data: key }, t));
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

test("a typed line break ends the password prompt: only the text before it is secret", () => {
  const passwordPrompt = { current: true };
  const ssh = target({ protocol: "ssh", passwordPrompt });
  ssh.send("secret\rls\r", "pwd");
  assert.deepEqual(ssh.session, ["secret\r", "ls\r", "pwd"]);
  assert.deepEqual(ssh.sensitive, [true, false, false]);
  assert.equal(passwordPrompt.current, false);

  const linePrompt = { current: true };
  const line = target({ protocol: "serial", serialLineMode: true, serialLineBuffer: { current: "" }, passwordPrompt: linePrompt });
  line.send("pw\rls\r");
  assert.deepEqual(line.session, ["pw\r", "ls\r"]);
  assert.deepEqual(line.sensitive, [true, false]);

  const plain = target({ protocol: "ssh" });
  plain.send("a\rb\r");
  assert.deepEqual(plain.session, ["a\rb\r"], "without a password prompt the text is written in one piece");
});

function kittyEncoder(flags: number): KittyKeyEncoder {
  const state = createKittyKeyboardModeState();
  pushKittyKeyboardModeFlags(state, flags);
  return {
    encodeKey: (event) => encodeKittyKeyEvent(state, event),
    encodeText: (text) => encodeKittyCompositionText(state, text),
  };
}

function keyInput(name: string): TerminalKeyInput {
  const result = encodeTerminalKey(name);
  assert.equal(result.ok, true);
  const step = (result as { step: TerminalKeyStep }).step;
  return { data: step.kind === "data" ? step.data : "\x03", ...(step.kind !== "wait" && step.keyEvent ? { keyEvent: step.keyEvent } : {}) };
}

test("Kitty protocol: keys are encoded as the program asked, like the keyboard", () => {
  const disambiguate = kittyEncoder(1);
  const kitty = (name: string, encoder = disambiguate) => encodeKeyInputForKitty(keyInput(name), encoder, false);
  assert.equal(kitty("Ctrl+C"), "\x1b[99;5u");
  assert.equal(kitty("Esc"), "\x1b[27u");
  assert.equal(kitty("Alt+x"), "\x1b[120;3u");
  // Keys the protocol leaves alone keep the legacy bytes.
  assert.equal(kitty("Enter"), "\r");
  assert.equal(kitty("q"), "q");
  assert.equal(kitty("Down"), "\x1b[B");
  // With event types the release follows the press.
  assert.equal(kitty("Esc", kittyEncoder(1 | 2)), "\x1b[27u\x1b[27;1:3u");
  // Reporting all keys: text as associated-text events, line breaks as Enter.
  const all = kittyEncoder(1 | 8 | 16);
  assert.equal(kitty("Enter", all), "\x1b[13u");
  assert.equal(encodeKeyInputForKitty({ data: "hi\r", text: true }, all, false), "\x1b[0;;104:105u\x1b[13u");
  assert.equal(encodeKeyInputForKitty({ data: "hi\r", text: true }, disambiguate, false), "hi\r");
});

test("protocol-encoded input skips line mode and local echo; Enter still ends a password prompt", () => {
  const all = kittyEncoder(1 | 8 | 16);
  const passwordPrompt = { current: true };
  const session: Array<[string, boolean]> = [];
  const screen: string[] = [];
  const t: TerminalKeyInputTarget = {
    protocol: "telnet",
    telnetLocalEcho: true,
    passwordPrompt,
    encode: (input) => encodeKeyInputForKitty(input, all, false),
    writeToSession: (data, sensitive) => session.push([data, sensitive]),
    writeToTerminal: (data) => screen.push(data),
  };
  writeTerminalKeyInput({ data: "pw\rls", text: true }, t);
  assert.deepEqual(session, [
    ["\x1b[0;;112:119u\x1b[13u", true],
    ["\x1b[0;;108:115u", false],
  ]);
  assert.equal(passwordPrompt.current, false);
  assert.deepEqual(screen, []);
});

test("serial character mode: Backspace erases the tracked character and its full width", () => {
  const session: Array<[string, string | undefined]> = [];
  const screen: string[] = [];
  const recorded: string[] = [];
  const t: TerminalKeyInputTarget = {
    protocol: "serial",
    serialLocalEcho: true,
    serialCharMode: {
      backspace: () => ({ eraseChar: "你", cells: 2 }),
      record: (data) => recorded.push(data),
    },
    writeToSession: (data, _sensitive, eraseChar) => session.push([data, eraseChar]),
    writeToTerminal: (data) => screen.push(data),
  };
  writeTerminalKeyInput({ data: "你", text: true }, t);
  writeTerminalKeyInput({ data: "\x7f" }, t);
  assert.deepEqual(session, [["你", undefined], ["\x7f", "你"]]);
  assert.deepEqual(recorded, ["你", "\x7f"]);
  assert.deepEqual(screen, ["你", "\b \b\b \b"]);
});
