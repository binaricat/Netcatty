import assert from "node:assert/strict";
import test from "node:test";

import {
  terminalDataToHtmlContent,
  terminalDataToPlainText,
} from "@/domain/terminalLogSanitizer.shared.cjs";
import {
  createReplaySafeTerminalLog,
  createReplaySafeTerminalLogSanitizer,
} from "./replaySafeTerminalLog";

test("plain text output is preserved in large chunks", () => {
  const chunk = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ\r\n".repeat(16 * 1024);
  const sanitizer = createReplaySafeTerminalLogSanitizer();

  assert.equal(sanitizer.append(chunk), chunk);
  assert.equal(sanitizer.append("tail\n"), "tail\n");
  assert.equal(sanitizer.finish(), "");
});

test("common shell clear sequence is safe to replay", () => {
  const log = createReplaySafeTerminalLog("login banner\n$ clear\n\x1b[H\x1b[2J\x1b[3Jafter clear\n");

  assert.equal(log, "login banner\n$ clear\n\r\nafter clear\r\n");
  assert.equal(log.includes("\x1b[2J"), false);
  assert.equal(log.includes("\x1b[3J"), false);
});

test("display clear followed by cursor home keeps prior replay history", () => {
  assert.equal(
    createReplaySafeTerminalLog("old1\nold2\n\x1b[2J\x1b[Hnew\n"),
    "old1\nold2\n\r\nnew\r\n",
  );
});

test("home erase-to-end clear keeps prior replay history", () => {
  assert.equal(
    createReplaySafeTerminalLog("before zellij\n$ zellij\n\x1b[H\x1b[Jzellij pane\n"),
    "before zellij\n$ zellij\n\r\nzellij pane\r\n",
  );
});

test("repeated home erase-to-end clears create fresh replay sections", () => {
  const log = createReplaySafeTerminalLog("history\n\x1b[2Jframe1\x1b[H\x1b[Jframe2\n");

  assert.equal(log, "history\n\r\nframe1\r\n\r\nframe2\r\n");
  assert.equal(log.includes("\x1b[H"), false);
  assert.equal(log.includes("\x1b[J"), false);
});

test("repeated cursor home before clear does not overwrite replay history", () => {
  const log = createReplaySafeTerminalLog("old1\nold2\n\x1b[H\x1b[H\x1b[2Jafter\n");

  assert.equal(log, "old1\nold2\n\r\nafter\r\n");
  assert.equal(log.includes("\x1b[H"), false);
});

test("mode controls after clear do not allow later home to overwrite history", () => {
  const log = createReplaySafeTerminalLog("history\n\x1b[H\x1b[2J\x1b[?25l\x1b[Hnew\n");

  assert.equal(log, "history\n\r\nnew\r\n");
  assert.equal(log.includes("\x1b[H"), false);
});

test("cursor positioning after clear is applied visually without overwriting replay history", () => {
  const log = createReplaySafeTerminalLog(
    "old1\nold2\n\x1b[2J\x1b[10;5Hpanel\x1b[999Aup\x1b[5Fprev\x1b[12drow\x1b[20Gcol\n",
  );

  assert.equal(
    log,
    "old1\nold2\n\r\nprev     up\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n    panel\r\n\r\n    row            col\r\n",
  );
  assert.equal(log.includes("\x1b[10;5H"), false);
  assert.equal(log.includes("\x1b[999A"), false);
  assert.equal(log.includes("\x1b[5F"), false);
  assert.equal(log.includes("\x1b[12d"), false);
  assert.equal(log.includes("\x1b[20G"), false);
});

test("cursor home after protected clear stays within new screen when no erase follows", () => {
  const log = createReplaySafeTerminalLog("old\n\x1b[2Jframe\x1b[H\x1b[?25ltext\n");

  assert.equal(log, "old\n\r\ntexte\r\n");
  assert.equal(log.includes("\x1b[H"), false);
});

test("single-character cursor controls after clear do not overwrite replay history", () => {
  const log = createReplaySafeTerminalLog("old\n\x1b[2J\x1bMri\x8dc1ri\x1bDind\x84c1ind\x1bEnel\x85c1nel\n");

  assert.equal(log, "old\n\r\nric1ri\r\n      ind\r\n         c1ind\r\nnel\r\nc1nel\r\n");
  assert.equal(log.includes("\x1bM"), false);
  assert.equal(log.includes("\x8d"), false);
  assert.equal(log.includes("\x1bD"), false);
  assert.equal(log.includes("\x84"), false);
  assert.equal(log.includes("\x1bE"), false);
  assert.equal(log.includes("\x85"), false);
});

test("queued cursor and erase controls before clear are not preserved", () => {
  const log = createReplaySafeTerminalLog("old\n\x1b[H\x1b[2;1H\x1b[K\x1b[s\x1b[u\x1b[?25l\x1b[2Jnew\n");

  assert.equal(log, "old\n\r\nnew\r\n");
  assert.equal(log.includes("\x1b[2;1H"), false);
  assert.equal(log.includes("\x1b[K"), false);
  assert.equal(log.includes("\x1b[s"), false);
  assert.equal(log.includes("\x1b[u"), false);
});

test("cursor save and restore are preserved before any protected clear", () => {
  const log = createReplaySafeTerminalLog("abc\x1b[sXYZ\x1b[u!");

  assert.equal(log, "abc\x1b[sXYZ\x1b[u!");
});

test("pending cursor-home controls are preserved when no clear follows", () => {
  const log = createReplaySafeTerminalLog("abc\x1b[H\x1b[s\x1b[2;1HXYZ");

  assert.equal(log, "abc\x1b[H\x1b[s\x1b[2;1HXYZ");
});

test("mode controls between home and erase do not preserve clear controls", () => {
  const log = createReplaySafeTerminalLog("history\n\x1b[H\x1b[?25l\x1b[Jnew\n");

  assert.equal(log, "history\n\r\nnew\r\n");
  assert.equal(log.includes("\x1b[H"), false);
  assert.equal(log.includes("\x1b[J"), false);
});

test("erase-display backward controls are applied within the new screen without wiping history", () => {
  const log = createReplaySafeTerminalLog("old\n\x1b[2Jnew\x1b[1Jafter\n");

  assert.equal(log, "old\n\r\n   after\r\n");
  assert.equal(log.includes("\x1b[1J"), false);
});

test("scrollback-only clears protect replay history", () => {
  const log = createReplaySafeTerminalLog("history\n\x1b[3J\x1b[Hoverwrite\n");

  assert.equal(log, "history\n\r\noverwrite\r\n");
  assert.equal(log.includes("\x1b[3J"), false);
  assert.equal(log.includes("\x1b[H"), false);
});

test("terminal control strings are stripped from replay data", () => {
  const log = createReplaySafeTerminalLog(
    "before\x1b]52;c;secret\x07mid\x1b]7;file://host/path\x1b\\"
      + "dcs\x1bP1$rpayload\x1b\\apc\x1b_payload\x1b\\pm\x1b^payload\x1b\\"
      + "sos\x1bXpayload\x1b\\c1sos\x98hidden\x9cafter",
  );

  assert.equal(log, "beforemiddcsapcpmsosc1sosafter");
  assert.equal(log.includes("\x1b"), false);
  assert.equal(log.includes("secret"), false);
  assert.equal(log.includes("payload"), false);
  assert.equal(log.includes("hidden"), false);
});

test("split terminal control strings are stripped before truncation", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  const hiddenPayload = "secret".repeat(200_000);
  let captured = "";

  captured += sanitizer.append("before\x1b]52;c;");
  captured = captured.slice(-1_000_000);
  captured += sanitizer.append(hiddenPayload);
  captured = captured.slice(-1_000_000);
  captured += sanitizer.append("\x07after");
  captured = captured.slice(-1_000_000);
  captured += sanitizer.finish();

  assert.equal(captured, "beforeafter");
  assert.equal(captured.includes("secret"), false);
});

test("overlong pending csi data is discarded until the sequence ends", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  const parameters = "1;".repeat(3000);

  const log = sanitizer.append(`before\x1b[${parameters}`)
    + sanitizer.append(parameters)
    + sanitizer.append("mafter")
    + sanitizer.finish();

  assert.equal(log, "beforeafter");
  assert.equal(log.includes(parameters.slice(0, 32)), false);
});

test("pending cursor-home lookahead controls are bounded before clear", () => {
  const controls = "\x1b[31m".repeat(900);
  const log = createReplaySafeTerminalLog(`old\n\x1b[H${controls}\x1b[2Jnew\n`);

  assert.equal(log, "old\n\r\nnew\r\n");
  assert.equal(log.includes("\x1b[31m"), false);
});

test("alternate-screen body is omitted from replay-safe connection logs", () => {
  const log = createReplaySafeTerminalLog(
    "before\n\x1b[?1049h\x1b[Hvim screen\n~\n\"file\" 0L, 0B\x1b[?1049lafter\n"
      + "\x1b[?47h\x1b[10;5Htop screen\n\x1b[?47l"
      + "\x1b[?25lcursor hidden\n",
  );

  assert.equal(log, "before\nafter\n\x1b[?25lcursor hidden\n");
  assert.equal(log.includes("vim screen"), false);
  assert.equal(log.includes("~"), false);
  assert.equal(log.includes("0L, 0B"), false);
  assert.equal(log.includes("top screen"), false);
  assert.equal(log.includes("\x1b[?1049h"), false);
  assert.equal(log.includes("\x1b[?1049l"), false);
  assert.equal(log.includes("\x1b[?47h"), false);
  assert.equal(log.includes("\x1b[?47l"), false);
  assert.equal(log.includes("\x1b[H"), false);
  assert.equal(log.includes("\x1b[10;5H"), false);
  assert.equal(log.includes("\x1b[?25l"), true);
});

test("alternate-screen omit tracks enter/leave split across chunks", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  const log = sanitizer.append("$ vim\n\x1b[?1049")
    + sanitizer.append("h~\nstatus\x1b[?1049")
    + sanitizer.append("l$ ")
    + sanitizer.finish();

  assert.equal(log, "$ vim\n$ ");
  assert.equal(log.includes("~"), false);
  assert.equal(log.includes("status"), false);
});

test("alternate-screen omit does not use plain-text fast path between chunks", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  const log = sanitizer.append("\x1b[?1049h")
    + sanitizer.append("~\nstatus")
    + sanitizer.append("\x1b[?1049l")
    + sanitizer.finish();

  assert.equal(log, "");
  assert.equal(log.includes("~"), false);
  assert.equal(log.includes("status"), false);
});

test("seeded alternate-screen sanitizer omits TUI paint until leave", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer({ alternateScreenActive: true });
  const log = sanitizer.append("~\nstatus")
    + sanitizer.append("\x1b[?1049l$ done")
    + sanitizer.finish();

  assert.equal(log, "$ done");
  assert.equal(log.includes("~"), false);
  assert.equal(log.includes("status"), false);
});

test("pending cursor-home is discarded when entering alternate screen", () => {
  const log = createReplaySafeTerminalLog("before\n\x1b[H\x1b[?1049hTUI\x1b[?1049lafter");

  assert.equal(log, "before\nafter");
  assert.equal(log.includes("\x1b[H"), false);
  assert.equal(log.includes("TUI"), false);
});

test("dec cursor save mode is not treated as alternate screen", () => {
  const log = createReplaySafeTerminalLog("before\n\x1b[?1048h\x1b[?1048l\x1b[10;5Hpositioned\n");

  assert.equal(log, "before\n\x1b[?1048h\x1b[?1048l\x1b[10;5Hpositioned\n");
});

test("cursor save and restore controls are stripped around protected clears", () => {
  const log = createReplaySafeTerminalLog("old\n\x1b[s\x1b7\x1b[2J\x1b[uafter\x1b8done\n");

  assert.equal(log, "old\n\x1b[s\x1b7\r\n\r\nafterdone\r\n");
  assert.equal(log.includes("\x1b[s"), true);
  assert.equal(log.includes("\x1b[u"), false);
  assert.equal(log.includes("\x1b7"), true);
  assert.equal(log.includes("\x1b8"), false);
});

test("terminal reset controls are dropped from replay data", () => {
  const log = createReplaySafeTerminalLog("before\x1bcafter\n");

  assert.equal(log, "before\r\n\r\nafter\r\n");
  assert.equal(log.includes("\x1bc"), false);
});

test("RIS during alternate screen restores logging of later shell output", () => {
  const log = createReplaySafeTerminalLog("before\n\x1b[?1049hTUI\x1bcshell-after\n");

  assert.equal(log, "before\n\r\nshell-after\r\n");
  assert.equal(log.includes("TUI"), false);
  assert.equal(log.includes("\x1bc"), false);
});

test("split RIS during alternate screen restores logging of later shell output", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();

  const log = sanitizer.append("before\n\x1b[?1049hTUI\x1b")
    + sanitizer.append("cshell-after\n")
    + sanitizer.finish();

  assert.equal(log, "before\n\r\nshell-after\r\n");
  assert.equal(log.includes("TUI"), false);
  assert.equal(log.includes("\x1bc"), false);
});

test("split terminal reset controls are dropped from replay data", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();

  const log = sanitizer.append("before\x1b")
    + sanitizer.append("cafter\n")
    + sanitizer.finish();

  assert.equal(log, "before\r\n\r\nafter\r\n");
  assert.equal(log.includes("\x1bc"), false);
});

test("non-clear cursor and color controls are preserved", () => {
  const input = "\x1b[H\x1b[31mred\x1b[0m\n";

  assert.equal(createReplaySafeTerminalLog(input), input);
});

test("post-clear character edits shift cells without moving the cursor", () => {
  const render = (body: string) => createReplaySafeTerminalLog("\x1b[2J\x1b[H" + body).trimEnd();
  assert.equal(render("abcde\x1b[2G\x1b[2PX"), "aXe");
  assert.equal(render("abe\x1b[3G\x1b[2@cd"), "abcde");
  assert.equal(render("a界b\x1b[2G\x1b[P"), "a b");
  assert.equal(render("a界b\x1b[3G\x1b[@"), "a   b");
  assert.equal(render("abc\x1b[2G\x1b[1 @"), "abc");
});

test("Windows ConPTY ED + CUP redraws preserve visual layout and clear history", () => {
  const prompt = "administrator@WIN-HOST C:\\Users\\Administrator>";
  const conptyStream = [
    // Initial ConPTY clear + viewport blank padding + CUP home banner paint
    "\x1b[?25l\x1b[2J\x1b[m\x1b[H",
    "\r\n".repeat(40),
    "\x1b[1;1HMicrosoft Windows [Version 10.0.26100.32230]\r\n",
    "(c) Microsoft Corporation. All rights reserved.",
    `\x1b[4;1H${prompt}`,
    // Redraw from CUP home + viewport padding + CUP back to prompt to type ipconfig
    "\x1b[1;1HMicrosoft Windows [Version 10.0.26100.32230]\r\n",
    "(c) Microsoft Corporation. All rights reserved.\r\n\r\n",
    prompt,
    "\r\n".repeat(35),
    `\x1b[4;${prompt.length + 1}Hipconfig\r\n`,
    "\x1b[6;1HWindows IP Configuration\r\n",
    "\x1b[8;1H   Default Gateway . . . . . . . . . : 192.168.242.2",
    // ConPTY positions next prompt via CUP instead of CRLF
    `\x1b[10;1H${prompt}dir\r\n`,
    "\x1b[12;1H Volume in drive C has no label.\r\n",
    // Later `cls` clears viewport; earlier history must remain preserved
    "\x1b[2J\x1b[H",
    `\x1b[1;1H${prompt}whoami\r\n`,
    "win-host\\administrator\r\n",
  ].join("");

  const log = createReplaySafeTerminalLog(conptyStream);
  const plain = terminalDataToPlainText(log);
  const lines = plain.split("\n");

  // No leading blank lines from dropped CUP after ED
  assert.equal(lines[0], "Microsoft Windows [Version 10.0.26100.32230]");
  // Banner is not duplicated by the CUP-home redraw
  assert.equal(
    lines.filter((line) => line.includes("Microsoft Windows [Version 10.0.26100.32230]")).length,
    1,
  );
  // First command sits on the prompt line, not separated by 35 blank lines
  assert.equal(lines.includes(`${prompt}ipconfig`), true);
  // Next prompt is on its own line, never glued to the previous output
  assert.equal(lines.includes("   Default Gateway . . . . . . . . . : 192.168.242.2"), true);
  assert.equal(lines.includes(`${prompt}dir`), true);
  assert.equal(plain.includes(`192.168.242.2${prompt}`), false);
  // Earlier history survives later cls/ED2
  assert.equal(lines.includes(" Volume in drive C has no label."), true);
  assert.equal(lines.includes(`${prompt}whoami`), true);
  assert.equal(lines.includes("win-host\\administrator"), true);
  // No raw cursor positioning or display erase sequences remain for LogView
  assert.equal(log.includes("\x1b[2J"), false);
  assert.equal(log.includes("\x1b[1;1H"), false);
  assert.equal(log.includes("\x1b[10;1H"), false);
});

test("post-clear virtual screen preserves SGR colors for LogView and bounds buffered lines", () => {
  const colored = createReplaySafeTerminalLog(
    "\x1b[2J\x1b[H\x1b[32mPS>\x1b[0m \x1b[93mdir\x1b[0m\r\n\x1b[38;2;10;20;30mrgb\x1b[0m\r\n",
  );
  assert.equal(colored, "\x1b[32mPS>\x1b[0m \x1b[93mdir\x1b[0m\r\n\x1b[38;2;10;20;30mrgb\x1b[0m\r\n");

  const sanitizer = createReplaySafeTerminalLogSanitizer();
  let streamed = sanitizer.append("before\r\n\x1b[2J\x1b[H");
  let drainedDuringAppend = false;
  for (let i = 0; i < 1200; i += 1) {
    const chunk = sanitizer.append(`line-${i}\r\n`);
    if (chunk) drainedDuringAppend = true;
    streamed += chunk;
  }
  streamed += sanitizer.finish();

  assert.equal(drainedDuringAppend, true);
  const plain = terminalDataToPlainText(streamed);
  assert.equal(plain.startsWith("before\n\nline-0\n"), true);
  assert.equal(plain.endsWith("line-1198\nline-1199"), true);
  assert.equal(plain.includes("line-999\nline-1000\nline-1001"), true);
});

test("successive ED2 + CUP clears preserve every cleared screen in order", () => {
  const input = "old\r\n\x1b[2Jone\r\n\x1b[2J\x1b[Htwo\r\n\x1b[2J\x1b[Hthree\r\n\x1b[2J\x1b[Hfour\r\n";
  const log = createReplaySafeTerminalLog(input);

  assert.equal(log, "old\r\n\r\none\r\n\r\ntwo\r\n\r\nthree\r\n\r\nfour\r\n");
  assert.equal(terminalDataToPlainText(log), "old\n\none\n\ntwo\n\nthree\n\nfour");
});

test("pre-clear SGR state is synchronized across virtual-screen handoff", () => {
  const resetAfterClear = createReplaySafeTerminalLog("\x1b[31mold\r\n\x1b[2J\x1b[0mnew\r\n");
  assert.equal(resetAfterClear, "\x1b[31mold\r\n\x1b[0m\r\nnew\r\n");
  assert.equal(
    terminalDataToHtmlContent(resetAfterClear),
    '<span style="color: var(--ansi-1, #cd3131)">old</span>\n\nnew',
  );

  const carriedAcrossClear = createReplaySafeTerminalLog(
    "\x1b[31mold\r\n\x1b[2Jstill-red\r\n\x1b[0mplain\r\n",
  );
  assert.equal(
    terminalDataToHtmlContent(carriedAcrossClear),
    '<span style="color: var(--ansi-1, #cd3131)">old</span>\n\n<span style="color: var(--ansi-1, #cd3131)">still-red</span>\nplain',
  );

  const resetByRis = createReplaySafeTerminalLog("\x1b[31mold\r\n\x1bcnew\r\n");
  assert.equal(
    terminalDataToHtmlContent(resetByRis),
    '<span style="color: var(--ansi-1, #cd3131)">old</span>\n\nnew',
  );

  const queuedSgrBeforeClear = createReplaySafeTerminalLog(
    "\x1b[H\x1b[31mstay\r\n\x1b[2J\x1b[0mnew\r\n",
  );
  assert.equal(
    terminalDataToHtmlContent(queuedSgrBeforeClear),
    '<span style="color: var(--ansi-1, #cd3131)">stay</span>\n\nnew',
  );
});

test("successive home + ED0 clears preserve every screen in replay-safe logs", () => {
  const input = "\x1b[2Jone\n\x1b[H\x1b[Jtwo\n\x1b[H\x1b[Jthree\n";
  const log = createReplaySafeTerminalLog(input);

  assert.equal(log, "one\r\n\r\ntwo\r\n\r\nthree\r\n");
  assert.equal(terminalDataToPlainText(log), "one\n\ntwo\n\nthree");
  // Default plain-text renderer still deduplicates TUI-style home + ED0.
  assert.equal(terminalDataToPlainText(input), "one\n\nthree");
});

test("post-clear newline-free flood is bounded by live virtual screen cell cap", () => {
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  const drained = sanitizer.append(`\x1b[2J${"a".repeat(250_000)}TAIL`);
  const tail = sanitizer.finish();

  assert.equal(drained, "");
  assert.equal(tail.length <= 100_000, true);
  assert.equal(tail.endsWith("TAIL"), true);

  const customSanitizer = createReplaySafeTerminalLogSanitizer({ maxBufferedCells: 200 });
  const customOut = customSanitizer.append(`\x1b[2J${"x".repeat(5_000)}END\b!\r\nline2\r\n`)
    + customSanitizer.finish();
  const customPlain = terminalDataToPlainText(customOut);
  assert.equal(customPlain.length <= 210, true);
  assert.equal(customPlain.endsWith("EN!\nline2"), true);
});

test("post-clear and post-RIS pathological CUP/CUD row targets are clamped without blowing up", () => {
  const cases = [
    "before\r\n\x1b[2J\x1b[100000000;1Hshort\r\n",
    "before\r\n\x1bc\x1b[100000000;1Hshort\r\n",
    "before\r\n\x1b[2J\x1b[100000000Bshort\r\n",
    "before\r\n\x1b[2J\x1b[100000000dshort\r\n",
  ];

  for (const input of cases) {
    const start = Date.now();
    const sanitizer = createReplaySafeTerminalLogSanitizer();
    const log = sanitizer.append(input) + sanitizer.finish();
    const elapsedMs = Date.now() - start;

    assert.equal(elapsedMs < 2000, true);
    const plain = terminalDataToPlainText(log);
    const lines = plain.split("\n");
    assert.equal(lines[0], "before");
    assert.equal(lines[lines.length - 1], "short");
    assert.equal(lines.length <= 1005, true);
  }
});

test("post-clear 900 x ~150-char transcript drains overflow instead of dropping early lines", () => {
  const lineCount = 900;
  const padding = "x".repeat(140);
  const makeLine = (i: number) => `line-${String(i).padStart(4, "0")}-${padding}`;

  // One line per append (matches Codex repro where cell cap previously dropped lines 0..336).
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  let streamed = sanitizer.append("\x1b[2J");
  let drainedDuringAppend = false;
  for (let i = 0; i < lineCount; i += 1) {
    const chunk = sanitizer.append(`${makeLine(i)}\r\n`);
    if (chunk) drainedDuringAppend = true;
    streamed += chunk;
  }
  streamed += sanitizer.finish();

  assert.equal(drainedDuringAppend, true);
  const lines = terminalDataToPlainText(streamed).split("\n");
  assert.equal(lines.length, lineCount);
  assert.equal(lines[0], makeLine(0));
  assert.equal(lines[336], makeLine(336));
  assert.equal(lines[337], makeLine(337));
  assert.equal(lines[lineCount - 1], makeLine(lineCount - 1));

  // Single-append bulk transcript also preserves every line from line 0 in order.
  const bulkInput = `\x1b[2J${Array.from({ length: lineCount }, (_, i) => `${makeLine(i)}\r\n`).join("")}`;
  const bulkLog = createReplaySafeTerminalLog(bulkInput);
  const bulkLines = terminalDataToPlainText(bulkLog).split("\n");
  assert.equal(bulkLines.length, lineCount);
  assert.equal(bulkLines[0], makeLine(0));
  assert.equal(bulkLines[lineCount - 1], makeLine(lineCount - 1));
});
