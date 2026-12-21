import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  isAsciiPunctuationKey,
  isUnchangedDeferredImeTextInput,
  shouldBlockKeyPressForImeTextInput,
  shouldCommitDeferredImeTextInput,
  shouldDeferCandidateSelectionKeyDownForLinuxIme,
  shouldDeferKeyDownForImeTextInput,
  resolveDeferredKeyupRelease,
  shouldDiscardStaleDeferredImeTextInput,
  shouldFlushDeferredImeTextInputOnKeyUp,
  shouldFlushStaleDeferredImeTextInput,
} from "./terminalImeTextInput";

const runtimeSource = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), "createXTermRuntime.ts"),
  "utf8",
);

test("isAsciiPunctuationKey accepts common remappable punctuation", () => {
  for (const key of [",", ".", "/", ";", "'", "[", "]", "\\", "-", "=", "`", "?", "!", ":", '"', "<", ">", "{", "}", "|", "_", "+", "~", "@", "#", "$", "%", "^", "&", "*", "(", ")"]) {
    assert.equal(isAsciiPunctuationKey(key), true, key);
  }
});

test("isAsciiPunctuationKey rejects letters, digits, space, and CJK", () => {
  for (const key of ["a", "Z", "0", " ", "，", "、", "？", "Enter", "ArrowLeft"]) {
    assert.equal(isAsciiPunctuationKey(key), false, key);
  }
});

test("shouldDeferKeyDownForImeTextInput defers bare ASCII punctuation keydowns", () => {
  assert.equal(
    shouldDeferKeyDownForImeTextInput({ type: "keydown", key: ",", keyCode: 188 }),
    true,
  );
  assert.equal(
    shouldDeferKeyDownForImeTextInput({ type: "keydown", key: "?", keyCode: 191 }),
    true,
  );
});

test("shouldDeferKeyDownForImeTextInput defers bare CJK punctuation keydowns", () => {
  for (const key of ["，", "。", "；", "？", "、", "：", "！", "「", "」"]) {
    assert.equal(shouldDeferKeyDownForImeTextInput({ type: "keydown", key }), true, key);
  }
});

test("shouldDeferKeyDownForImeTextInput leaves non-punctuation keys alone", () => {
  for (const key of ["a", "Z", "0", " ", "Enter", "ArrowLeft", "中", "Ａ", "１", "　", "，，"]) {
    assert.equal(shouldDeferKeyDownForImeTextInput({ type: "keydown", key }), false, key);
  }
});

test("shouldDeferKeyDownForImeTextInput leaves composition and modified keys alone", () => {
  for (const key of [",", "，"]) {
    for (const event of [
      { type: "keydown", key, keyCode: 229 },
      { type: "keydown", key, isComposing: true },
      { type: "keydown", key, ctrlKey: true },
      { type: "keydown", key, altKey: true },
      { type: "keydown", key, metaKey: true },
      { type: "keypress", key },
      { type: "keyup", key },
    ]) {
      assert.equal(shouldDeferKeyDownForImeTextInput(event), false, JSON.stringify(event));
    }
  }
});

test("shouldDeferCandidateSelectionKeyDownForLinuxIme defers digits 1-9 on Linux", () => {
  for (let i = 1; i <= 9; i++) {
    assert.equal(
      shouldDeferCandidateSelectionKeyDownForLinuxIme(
        { type: "keydown", key: `${i}`, code: `Digit${i}`, keyCode: 48 + i },
        true,
      ),
      true,
      `Digit${i}`,
    );
    assert.equal(
      shouldDeferCandidateSelectionKeyDownForLinuxIme(
        { type: "keydown", key: `${i}`, code: `Numpad${i}`, keyCode: 96 + i },
        true,
      ),
      true,
      `Numpad${i}`,
    );
  }
  assert.equal(
    shouldDeferCandidateSelectionKeyDownForLinuxIme({ type: "keydown", key: "2" }, true),
    true,
  );
});

test("NumLock-off actions and non-digit layouts keep their native keydown", () => {
  for (const [code, key] of [["Numpad1", "End"], ["Numpad2", "ArrowDown"], ["Numpad5", "Clear"], ["Digit2", "é"]]) {
    assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme({ code, key }, true, true), false);
  }
});

test("shouldDeferCandidateSelectionKeyDownForLinuxIme defers Space only when a Kitty path consumes its keydown", () => {
  const space = { type: "keydown", key: " ", code: "Space", keyCode: 32 };
  assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme(space, true, true), true);
  assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme(space, true, false), false);
  assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme(space, false, true), false);
  // Shift+Space is a TUI binding (candidate paging in some IMEs), not confirm.
  assert.equal(
    shouldDeferCandidateSelectionKeyDownForLinuxIme({ ...space, shiftKey: true }, true, true),
    false,
  );
  for (const event of [
    { ...space, keyCode: 229, kitty: true },
    { ...space, isComposing: true },
    { ...space, ctrlKey: true },
    { ...space, altKey: true },
    { ...space, metaKey: true },
    { ...space, type: "keypress" },
    { ...space, type: "keyup" },
  ]) {
    assert.equal(
      shouldDeferCandidateSelectionKeyDownForLinuxIme(event, true, true),
      false,
      JSON.stringify(event),
    );
  }
});

test("shouldDeferCandidateSelectionKeyDownForLinuxIme is limited to Linux digits", () => {
  const digit2 = { type: "keydown", key: "2", code: "Digit2", keyCode: 50 };
  assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme(digit2, false), false);
  for (const key of ["0", "a", " ", "Enter", "，", "２"]) {
    assert.equal(
      shouldDeferCandidateSelectionKeyDownForLinuxIme({ type: "keydown", key }, true),
      false,
      key,
    );
  }
  for (const event of [
    { ...digit2, keyCode: 229 },
    { ...digit2, isComposing: true },
    { ...digit2, ctrlKey: true },
    { ...digit2, altKey: true },
    { ...digit2, metaKey: true },
    { ...digit2, type: "keypress" },
    { ...digit2, type: "keyup" },
  ]) {
    assert.equal(
      shouldDeferCandidateSelectionKeyDownForLinuxIme(event, true),
      false,
      JSON.stringify(event),
    );
  }
});

test("shouldBlockKeyPressForImeTextInput only while a deferral is armed", () => {
  assert.equal(
    shouldBlockKeyPressForImeTextInput(",", { type: "keypress", key: "," }),
    true,
  );
  assert.equal(
    shouldBlockKeyPressForImeTextInput(null, { type: "keypress", key: "," }),
    false,
  );
  assert.equal(
    shouldBlockKeyPressForImeTextInput(",", { type: "keydown", key: "," }),
    false,
  );
});

test("shouldBlockKeyPressForImeTextInput still blocks the deferred keystroke itself", () => {
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      "/",
      { type: "keypress", key: "/", keyCode: 191 },
      191,
    ),
    true,
  );
  // Shift+/ reports "?" on keydown, so the deferral arms with "?".
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      "?",
      { type: "keypress", key: "?", keyCode: 191 },
      191,
    ),
    true,
  );
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      "/",
      { type: "keypress", key: "/", isComposing: true },
      191,
    ),
    true,
  );
});

test("blocks the remapped full-width keypress on the same physical key (Linux fcitx/Sogou)", () => {
  // Observed on Linux X11: GTK IME (fcitx + Sogou) forwards the ASCII keydown
  // "," (code Comma, keyCode 188) that arms the deferral, then Chromium
  // dispatches a keypress whose key/keyCode are already the full-width glyph
  // "，" (65292) on the same physical code before the insertText commit.
  // Without the code match the keypress reached xterm and the insertText
  // commit added the glyph a second time ("，，").
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      ",",
      { type: "keypress", key: "，", code: "Comma", keyCode: 65292 },
      188,
      "Comma",
    ),
    true,
  );
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      ".",
      { type: "keypress", key: "。", code: "Period", keyCode: 12290 },
      190,
      "Period",
    ),
    true,
  );
  // A different physical key stays unblocked.
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      ",",
      { type: "keypress", key: "。", code: "Period", keyCode: 12290 },
      188,
      "Comma",
    ),
    false,
  );
});

test("Linux candidate-selection digit: deferred keydown, glyph keypress blocked, insertText commits", () => {
  // Observed on Linux X11 fcitx + Sogou: "ni" then "2" dispatches keydown
  // "2" (code Digit2, keyCode 50) before the commit event. Deferring the
  // digit and blocking the glyph keypress by physical code lets the
  // insertText commit win instead of sending "2" and dropping the candidate.
  const keydown = { type: "keydown", key: "2", code: "Digit2", keyCode: 50 };
  assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme(keydown, true), true);
  assert.equal(shouldDeferKeyDownForImeTextInput(keydown), false);
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      keydown.key,
      { type: "keypress", key: "呢", code: "Digit2", keyCode: 50 },
      keydown.keyCode,
      keydown.code,
    ),
    true,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput(keydown.key, { inputType: "insertText", data: "呢" }),
    true,
  );
  // A raw digit with no IME remap flushes the unchanged key on keyup and
  // keeps the physical Kitty key path.
  assert.equal(isUnchangedDeferredImeTextInput("2", "2"), true);
  assert.equal(isUnchangedDeferredImeTextInput("2", "呢"), false);
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp("2", { type: "keyup", key: "2", keyCode: 50 }),
    true,
  );
});

test("Linux Kitty Space candidate confirm: deferred keydown, glyph keypress blocked, insertText commits", () => {
  // A TUI (herdr) negotiating Kitty flags (e.g. flags=7) consumes the Space
  // keydown (xterm's native Kitty evaluator sends it from keydown for any
  // non-zero flag set; Netcatty's encoder does so under report-all) and
  // preventDefaults, which makes the browser drop the IME Char event unless
  // the keydown is deferred first.
  const keydown = { type: "keydown", key: " ", code: "Space", keyCode: 32 };
  assert.equal(shouldDeferCandidateSelectionKeyDownForLinuxIme(keydown, true, true), true);
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      keydown.key,
      { type: "keypress", key: "我", code: "Space", keyCode: 25105 },
      keydown.keyCode,
      keydown.code,
    ),
    true,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput(keydown.key, { inputType: "insertText", data: "我" }),
    true,
  );
  // A plain space with no IME commit stays on the unchanged Kitty key path.
  assert.equal(isUnchangedDeferredImeTextInput(" ", " "), true);
  assert.equal(isUnchangedDeferredImeTextInput(" ", "我"), false);
  assert.equal(isUnchangedDeferredImeTextInput(" ", ""), false);
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp(" ", { type: "keyup", key: " ", keyCode: 32 }),
    true,
  );
});

test("a stale deferral must not swallow unrelated keypresses (#3103)", () => {
  // Uppercase letters are routed through keypress by xterm, so a blanket
  // keypress block turned one stale deferral into a terminal that ignored
  // everything typed afterwards.
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      "/",
      { type: "keypress", key: "X", keyCode: 88 },
      191,
    ),
    false,
  );
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      "/",
      { type: "keypress", key: "a", keyCode: 65 },
      191,
    ),
    false,
  );
  // A matching keyCode keeps the block when an IME rewrites the key label.
  assert.equal(
    shouldBlockKeyPressForImeTextInput(
      "/",
      { type: "keypress", key: "1", keyCode: 191 },
      191,
    ),
    true,
  );
});

test("a Windows IME release reporting Process must flush the deferred slash (#3103)", () => {
  // Windows + CJK IME in vi: keydown still reports the physical key while the
  // IME consumes it, then reports Process/229 on the release and never sends
  // an insertText the runtime would treat as a remap.
  let deferredKey: string | null = null;
  const keydown = { type: "keydown", key: "/", keyCode: 191 };
  if (shouldDeferKeyDownForImeTextInput(keydown)) deferredKey = keydown.key;
  assert.equal(deferredKey, "/");

  const release = { type: "keyup", key: "Process", keyCode: 229 };
  if (shouldFlushDeferredImeTextInputOnKeyUp(deferredKey, release)) deferredKey = null;
  assert.equal(deferredKey, null, "the deferral must not outlive its keystroke");

  // Input keeps flowing afterwards.
  assert.equal(
    shouldBlockKeyPressForImeTextInput(deferredKey, { type: "keypress", key: "x", keyCode: 88 }),
    false,
  );
});

test("a held key released while the deferral is armed keeps its own keyup identity", () => {
  // "/" is deferred (its own release was swallowed) and the user still holds
  // "a" with the other hand, so the "a" keyup lands first. The stale deferral
  // still ends, but that release is a real keyup, not an IME sentinel: it
  // keeps its own identity, and the deferred press is released separately.
  const deferredKey = "/";
  const heldKeyUp = { type: "keyup", key: "a", keyCode: 65, code: "KeyA" };
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp(deferredKey, heldKeyUp),
    true,
    "the stale deferral still ends on a real release",
  );
  assert.equal(
    resolveDeferredKeyupRelease(deferredKey, "Slash", heldKeyUp),
    "unrelated",
    "an unrelated release must not be rewritten to the deferred key",
  );
});

test("only IME sentinel releases take over the deferred key's release identity", () => {
  // Windows IMEs report Process/229 (occasionally Unidentified) as the release
  // of a key they consumed — those are the only releases that stand in for the
  // deferred punctuation key.
  assert.equal(
    resolveDeferredKeyupRelease("/", "Slash", { type: "keyup", key: "Process", keyCode: 229 }),
    "deferred",
  );
  assert.equal(
    resolveDeferredKeyupRelease("/", "Slash", { type: "keyup", key: "Unidentified" }),
    "deferred",
  );
  assert.equal(
    resolveDeferredKeyupRelease("/", "Slash", { type: "keyup", key: "/", keyCode: 191 }),
    "own",
    "a matched release already encodes from the real event",
  );
  assert.equal(
    resolveDeferredKeyupRelease("/", "Slash", {
      type: "keyup",
      key: "1",
      keyCode: 191,
      code: "Slash",
    }),
    "own",
    "a release of the same physical key already pairs the flushed press",
  );
  assert.equal(
    resolveDeferredKeyupRelease("/", "Slash", { type: "keyup", key: "Shift", keyCode: 16 }),
    "own",
  );
  assert.equal(
    resolveDeferredKeyupRelease("/", "Slash", {
      type: "keyup",
      key: "a",
      keyCode: 65,
      code: "KeyA",
      ctrlKey: true,
    }),
    "own",
  );
  assert.equal(
    resolveDeferredKeyupRelease(null, null, { type: "keyup", key: "Process", keyCode: 229 }),
    "own",
  );
});

test("a deferral left without release or insertText recovers on the next keystroke (#3103)", () => {
  let deferredKey: string | null = null;
  const keydown = { type: "keydown", key: "/", keyCode: 191 };
  if (shouldDeferKeyDownForImeTextInput(keydown)) deferredKey = keydown.key;
  assert.equal(deferredKey, "/");

  // No insertText and no keyup at all; the user then types a plain letter.
  const nextKeyDown = { type: "keydown", key: "a", keyCode: 65 };
  if (shouldFlushStaleDeferredImeTextInput(deferredKey, nextKeyDown)) deferredKey = null;
  assert.equal(deferredKey, null, "the stale deferral must flush before the new keystroke");
  assert.equal(
    shouldBlockKeyPressForImeTextInput(deferredKey, { type: "keypress", key: "a", keyCode: 65 }),
    false,
  );
});

test("a modified keydown discards the stale deferral instead of flushing it", () => {
  // The IME swallowed the "/" release and the user then interrupts with
  // Ctrl+C. Flushing there would inject "/" in front of the interrupt, and
  // keeping the deferral armed would inject it before the next character, so
  // the lost keystroke is dropped instead.
  assert.equal(
    shouldFlushStaleDeferredImeTextInput("/", {
      type: "keydown",
      key: "c",
      keyCode: 67,
      ctrlKey: true,
    }),
    false,
  );
  assert.equal(
    shouldDiscardStaleDeferredImeTextInput("/", {
      type: "keydown",
      key: "c",
      keyCode: 67,
      ctrlKey: true,
    }),
    true,
  );
  assert.equal(
    shouldDiscardStaleDeferredImeTextInput("/", {
      type: "keydown",
      key: "Tab",
      keyCode: 9,
      altKey: true,
    }),
    true,
  );
  assert.equal(
    shouldDiscardStaleDeferredImeTextInput("/", {
      type: "keydown",
      key: "d",
      keyCode: 229,
      ctrlKey: true,
      isComposing: true,
    }),
    false,
    "a composition still owns the keystroke and resolves via insertText",
  );
  assert.equal(
    shouldDiscardStaleDeferredImeTextInput("/", { type: "keydown", key: "a", keyCode: 65 }),
    false,
  );
  assert.equal(
    shouldDiscardStaleDeferredImeTextInput(null, {
      type: "keydown",
      key: "c",
      keyCode: 67,
      ctrlKey: true,
    }),
    false,
  );
});

test("auto-repeat and modifier keystrokes keep the deferral armed", () => {
  // Same-key keydown is auto-repeat: re-arm instead of flushing, so a held key
  // does not emit an extra character per repeat.
  assert.equal(
    shouldFlushStaleDeferredImeTextInput("/", { type: "keydown", key: "/", keyCode: 191 }),
    false,
  );
  assert.equal(
    shouldFlushStaleDeferredImeTextInput("/", { type: "keydown", key: "Shift", keyCode: 16 }),
    false,
  );
  assert.equal(
    shouldFlushStaleDeferredImeTextInput("/", {
      type: "keydown",
      key: "d",
      keyCode: 229,
      isComposing: true,
    }),
    false,
  );
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp("/", { type: "keyup", key: "Shift", keyCode: 16 }),
    false,
  );
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp("/", {
      type: "keyup",
      key: "c",
      keyCode: 67,
      ctrlKey: true,
    }),
    false,
  );
});

test("an active composition still resolves the deferred keystroke via insertText", () => {
  // The IME absorbed the punctuation into a composition: the composing release
  // must not flush the ASCII key ahead of the committed glyph.
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp("/", {
      type: "keyup",
      key: "/",
      keyCode: 191,
      isComposing: true,
    }),
    false,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput("/", { inputType: "insertText", data: "、" }),
    true,
  );
});

test("a matched keyup still flushes the English punctuation fallback (#2833)", () => {
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp("/", { type: "keyup", key: "/", keyCode: 191 }),
    true,
  );
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp(null, { type: "keyup", key: "/", keyCode: 191 }),
    false,
  );
  assert.equal(
    shouldFlushDeferredImeTextInputOnKeyUp("/", { type: "keydown", key: "/", keyCode: 191 }),
    false,
  );
});

test("shouldCommitDeferredImeTextInput accepts insertText payloads while deferred", () => {
  assert.equal(
    shouldCommitDeferredImeTextInput(",", { inputType: "insertText", data: "，" }),
    true,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput(",", { inputType: "insertText", data: "," }),
    true,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput(null, { inputType: "insertText", data: "，" }),
    false,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput(",", { inputType: "insertFromPaste", data: "，" }),
    false,
  );
  assert.equal(
    shouldCommitDeferredImeTextInput(",", { inputType: "insertText", data: null }),
    false,
  );
});

test("macOS Pinyin halfwidth insertText can commit after a fullwidth keydown (#4653)", () => {
  let deferredKey: string | null = null;
  const keydown = { type: "keydown", key: "，", code: "Comma", keyCode: 188 };
  if (shouldDeferKeyDownForImeTextInput(keydown)) deferredKey = keydown.key;
  assert.equal(deferredKey, "，");
  assert.equal(
    shouldCommitDeferredImeTextInput(deferredKey, { inputType: "insertText", data: "," }),
    true,
  );
});

test("isUnchangedDeferredImeTextInput detects only ASCII punctuation flush", () => {
  assert.equal(isUnchangedDeferredImeTextInput(",", ","), true);
  assert.equal(isUnchangedDeferredImeTextInput(",", "，"), false);
  assert.equal(isUnchangedDeferredImeTextInput("，", "，"), false);
  assert.equal(isUnchangedDeferredImeTextInput("，", ","), false);
  assert.equal(isUnchangedDeferredImeTextInput(null, ","), false);
});

test("createXTermRuntime defers ASCII punctuation keydowns to insertText", () => {
  assert.match(runtimeSource, /shouldDeferKeyDownForImeTextInput\(e\)/);
  assert.match(
    runtimeSource,
    /shouldDeferCandidateSelectionKeyDownForLinuxIme\(\s*e,\s*platform === "linux",\s*kittySequenceForKeyDown !== null \|\|\s*readNativeKittyKeyboardFlags\(term\) > 0,\s*\)/,
  );
  assert.match(runtimeSource, /armImeTextInputDeferral\(e\)/);
  assert.match(
    runtimeSource,
    /shouldBlockKeyPressForImeTextInput\(\s*imeTextInputDeferredKey,\s*e,\s*imeTextInputDeferredKittyEvent\?\.keyCode \?\? null,\s*imeTextInputDeferredKittyEvent\?\.code \?\? null,\s*\)/,
  );
  assert.match(
    runtimeSource,
    /shouldCommitDeferredImeTextInput\(imeTextInputDeferredKey, event\)/,
  );
  assert.match(runtimeSource, /commitImeTextInput\(event\.data\)/);
  assert.match(runtimeSource, /isUnchangedDeferredImeTextInput\(deferredKey, text\)/);
  assert.match(runtimeSource, /imeTextInputDeferredKittyEvent/);
  // Manual commit bypasses xterm onUserInput; clear selection unless preserved.
  assert.match(
    runtimeSource,
    /!ctx\.terminalSettingsRef\.current\?\.preserveSelectionOnInput/,
  );
  assert.match(runtimeSource, /term\.clearSelection\(\)/);
  const clearSelIdx = runtimeSource.indexOf("term.clearSelection()");
  const commitIdx = runtimeSource.indexOf("const commitImeTextInput = (text: string)");
  const firstHandleIdx = runtimeSource.indexOf(
    "handleTerminalInputData",
    commitIdx,
  );
  assert.ok(
    commitIdx >= 0 &&
      clearSelIdx > commitIdx &&
      firstHandleIdx > clearSelIdx,
  );
  // Must run before Kitty/xterm send the half-width key from keydown.
  const deferIdx = runtimeSource.indexOf("shouldDeferKeyDownForImeTextInput(e)");
  const kittySendIdx = runtimeSource.indexOf("if (kittySequenceForKeyDown)");
  assert.ok(deferIdx >= 0 && kittySendIdx > deferIdx);
  // Unchanged ASCII must encode via Kitty key events, not composition text.
  const unchangedIdx = runtimeSource.indexOf("isUnchangedDeferredImeTextInput(deferredKey, text)");
  const compositionIdx = runtimeSource.indexOf(
    "encodeKittyCompositionText(kittyKeyboardMode, sanitizedText)",
  );
  assert.ok(unchangedIdx >= 0 && compositionIdx > unchangedIdx);
  // Even when the source writes the literal glyph, broadcast peers still get
  // the deferred physical key (with legacy fallback), not composition text.
  const armIdx = runtimeSource.indexOf("const armImeTextInputDeferral");
  assert.ok(armIdx >= 0);
  const armSlice = runtimeSource.slice(armIdx, armIdx + 700);
  assert.match(
    armSlice,
    /imeTextInputDeferredKittyEvent = toKittyKeyboardEvent\(event\)/,
  );
  assert.doesNotMatch(
    armSlice,
    /imeTextInputDeferredKittyEvent = kittyKeyboardProtocolEnabled/,
  );
  const unchangedFallbackIdx = runtimeSource.indexOf(
    "isUnchangedDeferredImeTextInput(deferredKey, text))",
    unchangedIdx + 1,
  );
  assert.ok(unchangedFallbackIdx > unchangedIdx);
  assert.match(
    runtimeSource.slice(unchangedFallbackIdx, unchangedFallbackIdx + 1800),
    /handleTerminalInputData\(text, \{ perCharacterWrites: shouldSplitImeTextInputForWire\(text\) \}\);[\s\S]*shouldTrackKittyKeyRelease\(kittyKeyboardMode, pressEvent\)[\s\S]*upsertKittyKeyboardForwardedPress\(\s*kittyForwardedKeys,[\s\S]*broadcastKittyInput\(\{[\s\S]*kind: "key",[\s\S]*fallbackToLegacy: true,/,
  );
  // Remap path must fall back to literal text when composition encoding is null
  // (report-all without associated text).
  assert.match(
    runtimeSource.slice(compositionIdx, compositionIdx + 560),
    /if \(encoded\) \{[\s\S]*handleTerminalInputData\(encoded, \{ source: "kitty" \}\);[\s\S]*\} else \{[\s\S]*handleTerminalInputData\(sanitizedText, \{\s*perCharacterWrites: shouldSplitImeTextInputForWire\(sanitizedText\),?\s*\}\);/,
  );
});

test("createXTermRuntime recovers a stuck IME punctuation deferral (#3103)", () => {
  // Any real key release ends the deferral, not just an exact key match.
  const keyupIdx = runtimeSource.indexOf('if (e.type === "keyup")');
  assert.ok(keyupIdx >= 0);
  const keyupSlice = runtimeSource.slice(keyupIdx, keyupIdx + 3600);
  assert.match(
    keyupSlice,
    /shouldFlushDeferredImeTextInputOnKeyUp\(imeTextInputDeferredKey, e\)/,
  );
  assert.match(keyupSlice, /flushImeTextInputDeferral\(\);/);
  // Only an IME sentinel release (Process/229/Unidentified) takes over the
  // deferred key's release identity; an unrelated keyup keeps its own identity
  // and the flushed press is released separately.
  assert.match(
    keyupSlice,
    /resolveDeferredKeyupRelease\(\s*imeTextInputDeferredKey,\s*deferredKittyEvent\?\.code \?\? null,\s*e,?\s*\)/,
  );
  assert.match(keyupSlice, /releaseMode === "deferred"/);
  assert.match(keyupSlice, /releaseMode === "unrelated"/);
  assert.match(
    keyupSlice,
    /\.\.\.deferredKittyEvent,\s*type: "keyup",/,
  );
  const kittyReleaseIdx = keyupSlice.indexOf("toKittyKeyboardEvent(releaseEvent)");
  assert.ok(kittyReleaseIdx > keyupSlice.indexOf("flushImeTextInputDeferral();"));

  // The stale flush runs on keydown, after the broadcast guard and before the
  // composition handling, so a wedged deferral cannot survive a new keystroke.
  const staleIdx = runtimeSource.indexOf(
    "shouldFlushStaleDeferredImeTextInput(imeTextInputDeferredKey, e)",
  );
  assert.ok(staleIdx > keyupIdx);
  const keydownGuardIdx = runtimeSource.indexOf("if (handlingKittyBroadcast) return true;", keyupIdx);
  const keyCode229Idx = runtimeSource.indexOf("if (e.keyCode === 229) {", keyupIdx);
  assert.ok(
    keydownGuardIdx > keyupIdx &&
      staleIdx > keydownGuardIdx &&
      keyCode229Idx > staleIdx,
  );
  assert.match(
    runtimeSource.slice(staleIdx - 400, staleIdx + 200),
    /flushImeTextInputDeferral\(\);/,
  );
  // The recovery runs because the deferred key's release will never arrive, so
  // the press emitted by the flush must be paired with a synthesized release
  // instead of staying forwarded until focus loss.
  const recoverySlice = runtimeSource.slice(staleIdx, staleIdx + 500);
  assert.match(recoverySlice, /deferredKittyEvent = imeTextInputDeferredKittyEvent/);
  assert.match(recoverySlice, /releaseForwardedKittyPress\(\s*\{\s*\.\.\.deferredKittyEvent,\s*type: "keyup",?\s*\}\s*\)/);
  // A modified keydown (Ctrl+C, Alt+…) drops the lost keystroke instead of
  // injecting it in front of the interrupt or shortcut.
  assert.match(
    runtimeSource.slice(staleIdx, staleIdx + 700),
    /shouldDiscardStaleDeferredImeTextInput\(imeTextInputDeferredKey, e\)/,
  );
});
