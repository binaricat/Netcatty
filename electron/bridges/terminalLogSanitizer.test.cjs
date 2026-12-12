const test = require("node:test");
const assert = require("node:assert/strict");
const {
  createTerminalTextRenderer,
  terminalDataToPlainText,
  terminalCursorLine,
  terminalCursorState,
} = require("./terminalLogSanitizer.cjs");
const { terminalDataToHtml } = require("./sessionLogsBridge.cjs");

test("plain text rendering applies backspace edits", () => {
  assert.equal(terminalDataToPlainText("hellp\bo\n"), "hello");
});

test("cursor state preserves ambiguous blank replacement output", () => {
  const prompt = "prompt> ";
  for (const width of [1, 2, 5, 11]) {
    const output = prompt + "x".repeat(width) + "\b".repeat(width)
      + " ".repeat(width) + "\b".repeat(width);
    const expected = { line: prompt + " ".repeat(width), column: prompt.length };
    assert.deepEqual(terminalCursorState(output), expected);
    const renderer = createTerminalTextRenderer();
    for (const ch of output) renderer.feed(ch);
    assert.equal(renderer.getCursorLine(), expected.line);
  }
  assert.deepEqual(terminalCursorState(`${prompt}\x1b[?1049halt`), { line: "", column: 0 });
});

test("cursor columns use display widths without inserting padding into log text", () => {
  const text = "\u754c\u{1f600}e\u0301";
  assert.deepEqual(terminalCursorState(text), { line: text, column: 5 });
  assert.equal(terminalDataToPlainText(text), text);
  const renderer = createTerminalTextRenderer();
  for (const ch of text) renderer.feed(ch);
  assert.equal(renderer.getCursorLine(), text);
  assert.equal(renderer.toHtmlContent().replace(/<[^>]*>/g, ""), text);
});

test("wide-cell overwrites, erases and preserved screens render complete glyphs", () => {
  assert.equal(terminalDataToPlainText("\u754cA\rX"), "X A");
  assert.equal(terminalDataToPlainText("\u754cA\r\x1b[CX"), " XA");
  assert.equal(terminalDataToPlainText("A\u754cB\r\x1b[2CX"), "A XB");
  assert.equal(terminalDataToPlainText("\u754cA\r\x1b[C\x1b[K"), "");
  assert.equal(terminalDataToPlainText("\u754c\x1b[2J\x1b[H\u65b0"), "\u754c\n\u65b0");
});

test("wide and combining erasures preserve displayed blanks", () => {
  const prompt = "\u754c> ";
  for (const text of ["\u754c", "\u{1f600}"]) {
    const erased = prompt + text + "\b\b  \b\b";
    assert.deepEqual(terminalCursorState(erased), {
      line: prompt + "  ", column: 4,
    });
  }
  assert.equal(terminalCursorState(prompt + "e\u0301\b \b").line, prompt + " ");
  const partial = terminalCursorState(prompt + "\u{1f44d}\u{1f3fd}\b\b  \b\b");
  assert.equal(partial.column, 6);
  assert.equal(partial.line, prompt + "\u{1f44d}  ");
});

test("spacing marks and soft hyphens remain separate input cells", () => {
  for (const suffix of ["\u093e", "\u00ad"]) {
    assert.equal(terminalCursorState("x" + suffix).column, 2);
    const afterDelete = terminalCursorState("x" + suffix + "\b \b");
    assert.equal(afterDelete.column, 1);
    assert.equal(afterDelete.line, "x ");
  }
  assert.equal(terminalCursorState("\u1100\u1161\u11a8").column, 2);
});

test("plain text rendering applies carriage-return overwrites", () => {
  assert.equal(terminalDataToPlainText("progress 10%\rprogress 100%\n"), "progress 100%");
});

test("plain text rendering applies erase-line controls", () => {
  assert.equal(terminalDataToPlainText("loading...\r\x1b[Kdone\n"), "done");
});

test("erase display from carriage return preserves overwrite semantics", () => {
  assert.equal(terminalDataToPlainText("progress 10%\r\x1b[Jprogress 20%\n"), "progress 20%");
});

test("stateful renderer handles CSI sequences split across chunks", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("red \x1b[");
  renderer.feed("31mtext\x1b[0m\n");
  assert.equal(renderer.finish(), "red text");
});

test("plain text rendering removes OSC payloads", () => {
  assert.equal(terminalDataToPlainText("before\x1b]0;secret title\x07after\n"), "beforeafter");
});

test("HTML rendering escapes content and strips terminal controls", () => {
  const html = terminalDataToHtml("a < b\x1b[31m & c\x1b[0m\r\x1b[Kdone\n", "host<1>", 0);
  assert.equal(html.includes("\x1b"), false);
  assert.equal(html.includes("[31m"), false);
  assert.equal(html.includes("done"), true);
  assert.equal(html.includes("a &lt; b"), false);
  assert.equal(html.includes("host&lt;1&gt;"), true);
});

test("display clear preserves prior log history", () => {
  assert.equal(
    terminalDataToPlainText("login banner\n$ tmux\n\x1b[H\x1b[2Jtmux pane\n"),
    "login banner\n$ tmux\n\ntmux pane",
  );
});

test("ED3 after ED2 does not add a duplicate log separator", () => {
  assert.equal(
    terminalDataToPlainText("login banner\n$ clear\n\x1b[H\x1b[2J\x1b[3Jafter clear\n"),
    "login banner\n$ clear\n\nafter clear",
  );
});

test("cursor home after display clear stays within the new log screen", () => {
  assert.equal(
    terminalDataToPlainText("old1\nold2\n\x1b[2J\x1b[Hnew\n"),
    "old1\nold2\n\nnew",
  );
});

test("erase display backward after full clear preserves prior log history", () => {
  assert.equal(
    terminalDataToPlainText("old\n\x1b[2Jnew\x1b[1Jafter\n"),
    "old\n\n   after",
  );
});

test("clear from home preserves prior log history", () => {
  assert.equal(
    terminalDataToPlainText("before zellij\n$ zellij\n\x1b[H\x1b[Jzellij pane\n"),
    "before zellij\n$ zellij\n\nzellij pane",
  );
});

test("home clear repaint updates current preserved screen instead of appending frames", () => {
  assert.equal(
    terminalDataToPlainText("before tui\n\x1b[H\x1b[Jframe one\n\x1b[H\x1b[Jframe two\n"),
    "before tui\n\nframe two",
  );
});

test("home ED2 preserves cleared screens even without ED3", () => {
  assert.equal(
    terminalDataToPlainText("before tui\n\x1b[H\x1b[2Jframe one\n\x1b[H\x1b[2Jframe two\n"),
    "before tui\n\nframe one\n\nframe two",
  );
});

test("repeated ED2 preserves cleared screens even without ED3", () => {
  assert.equal(
    terminalDataToPlainText("before tui\n\x1b[2Jframe one\r\x1b[2Jframe two\n"),
    "before tui\n\nframe one\n\nframe two",
  );
});

test("redundant ED2 keeps pending cleared screen when current screen is empty", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x1b[2Jfirst\x1b[2J\x1b[2Jsecond\n"),
    "before\n\nfirst\n\n     second",
  );
});

test("home ED2 preserves each cleared shell frame without ED3", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x1b[H\x1b[2Jone\n\x1b[H\x1b[2Jtwo\n"),
    "before\n\none\n\ntwo",
  );
});

test("home ED2 repaint does not accumulate every intermediate frame", () => {
  assert.equal(
    terminalDataToPlainText("before tui\n\x1b[H\x1b[2Jframe one\n\x1b[H\x1b[2Jframe two\n\x1b[H\x1b[2Jframe three\n"),
    "before tui\n\nframe two\n\nframe three",
  );
});

test("committing pending ED2 preserves cursor movement before printable output", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x1b[H\x1b[2Jone\n\x1b[2J\x1b[10;5Htext\n"),
    "before\n\none\n\n\n\n\n\n\n\n\n\n\n    text",
  );
});

test("pending ED2 snapshot rendering does not mutate repaint state", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("before tui\n\x1b[H\x1b[2Jframe one\n\x1b[H\x1b[2Jframe two\n");
  assert.equal(
    renderer.toString({ includePendingClearedScreen: true }),
    "before tui\n\nframe one\n\nframe two",
  );

  renderer.feed("\x1b[H\x1b[2Jframe three\n");
  assert.equal(renderer.finish(), "before tui\n\nframe two\n\nframe three");
});

test("later shell clear preserves intervening screen output", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x1b[H\x1b[2Jfirst screen\n\x1b[H\x1b[2J\x1b[3Jsecond screen\n"),
    "before\n\nfirst screen\n\nsecond screen",
  );
});

test("standalone ED3 preserves current visible screen", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x1b[H\x1b[2Jscreen\n\x1b[3Jafter\n"),
    "before\n\nscreen\nafter",
  );
});

test("alternate screen body is omitted from plain text session logs", () => {
  assert.equal(
    terminalDataToPlainText(
      "$ vim file\n\x1b[?1049h\x1b[H~\n~\n\"file\" 0L, 0B\x1b[?1049l$ ls\n",
    ),
    "$ vim file\n$ ls",
  );
});

test("alternate screen omit tracks enter/leave split across chunks", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("$ vim\n\x1b[?1049");
  renderer.feed("h\x1b[H~\nstatus line");
  renderer.feed("\x1b[?1049l$ done\n");
  assert.equal(renderer.finish(), "$ vim\n$ done");
});

test("seeded alternate screen omits TUI paint until leave", () => {
  const renderer = createTerminalTextRenderer({ alternateScreenActive: true });
  renderer.feed("~\nstatus line\n");
  renderer.feed("\x1b[?1049l$ done\n");
  assert.equal(renderer.finish(), "$ done");
});

test("legacy smcup/rmcup alternate screen modes are omitted", () => {
  assert.equal(
    terminalDataToPlainText("shell\n\x1b[?47hTUI\n\x1b[?47lafter\n"),
    "shell\nafter",
  );
  assert.equal(
    terminalDataToPlainText("shell\n\x1b[?1047hTUI\n\x1b[?1047lafter\n"),
    "shell\nafter",
  );
});

test("RIS during alternate screen restores logging of later shell output", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x1b[?1049hTUI\x1bcshell-after\n"),
    "before\nshell-after",
  );
});

test("split RIS during alternate screen restores logging of later shell output", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("before\n\x1b[?1049hTUI\x1b");
  renderer.feed("cshell-after\n");
  assert.equal(renderer.finish(), "before\nshell-after");
});

test("RIS after mid-line TUI does not glue post-reset shell text", () => {
  assert.equal(
    terminalDataToPlainText("before\x1b[?1049hTUI\x1bcshell-after\n"),
    "before\nshell-after",
  );
});

test("RIS resets SGR so post-reset text is not colored from pre-entry style", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[31mbefore\x1b[?1049hTUI\x1bcshell-after\n");
  const html = renderer.toHtmlContent();
  assert.match(html, /shell-after/);
  // Pre-entry red SGR must not wrap post-RIS shell text.
  assert.equal(/color:\s*var\(--ansi-1[^)]*\)[^"]*"[^>]*>shell-after/.test(html), false);
  assert.match(html, /color:\s*var\(--ansi-1[^)]*\)[^"]*"[^>]*>before/);
});

test("RIS rebases screen so later cursor-home does not overwrite history", () => {
  // Post-reset "shell" can be partially overwritten by home+write on the new
  // screen ("newll"), but pre-RIS history ("before") must remain intact.
  // Without rebasing, CSI H would rewrite history into something like "newore".
  const log = terminalDataToPlainText("before\x1bcshell\x1b[Hnew");
  assert.equal(log.startsWith("before\n"), true);
  assert.equal(log.includes("new"), true);
  assert.equal(log.startsWith("newore"), false);
  assert.equal(log, "before\nnewll");
});


test("C1 CSI alternate-screen modes are omitted like ESC [ forms", () => {
  assert.equal(
    terminalDataToPlainText("before\n\x9b?1049hTUI\n\x9b?1049lafter\n"),
    "before\nafter",
  );
  assert.equal(
    terminalDataToPlainText("before\n\x9b?47hTUI\n\x9b?47lafter\n"),
    "before\nafter",
  );
});

test("split C1 CSI alternate-screen enter still omits TUI paint", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("before\n\x9b?1049");
  renderer.feed("h~\nstatus\n");
  renderer.feed("\x9b?1049l$ done\n");
  assert.equal(renderer.finish(), "before\n$ done");
});

test("SGR colors are emitted as themeable CSS variables with hex fallbacks", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[31mred \x1b[91mbright-red \x1b[44mbg-blue \x1b[0mplain\n");
  const html = renderer.toHtmlContent();
  // Basic / bright / background colors map to --ansi-N variables so the
  // wrapping HTML page can swap palettes for light and dark themes.
  assert.match(html, /color:\s*var\(--ansi-1, #cd3131\)[^"]*"[^>]*>red/);
  assert.match(html, /color:\s*var\(--ansi-9, #f14c4c\)[^"]*"[^>]*>bright-red/);
  assert.match(html, /color:\s*#f14c4c; background-color:\s*#2472c8/);
});

test("256-color base and cube foregrounds use themeable variables", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[38;5;1mbase\x1b[0m \x1b[38;5;208mcube\n");
  const html = renderer.toHtmlContent();
  assert.match(html, /color:\s*var\(--ansi-1, #cd3131\)[^"]*"[^>]*>base/);
  assert.match(html, /color:\s*var\(--term-custom-ff8700, #ff8700\)[^"]*"[^>]*>cube/);
});

test("inverse text falls back to themeable default background/foreground", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[7minversed\x1b[0m\n");
  const html = renderer.toHtmlContent();
  assert.match(
    html,
    /color:\s*var\(--term-default-bg, #1e1e1e\); background-color:\s*var\(--term-default-fg, #d4d4d4\)/,
  );
});

test("explicit backgrounds preserve original foreground/background pairs across themes", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[37;41mERROR\x1b[0m \x1b[40mTEXT\x1b[0m \x1b[38;5;15;48;5;1mindexed\x1b[0m \x1b[31;7minverse\x1b[0m \x1b[48;2;0;0;0mRGB background\x1b[0m");
  const html = renderer.toHtmlContent();
  assert.match(html, /color: #e5e5e5; background-color: #cd3131[^>]*>ERROR/);
  assert.match(html, /color: #d4d4d4; background-color: #000000[^>]*>TEXT/);
  assert.match(html, /color: #ffffff; background-color: #cd3131[^>]*>indexed/);
  assert.match(html, /color: #1e1e1e; background-color: #cd3131[^>]*>inverse/);
  assert.match(html, /color: #d4d4d4; background-color: #000000[^>]*>RGB background/);
});

test("line timestamps follow writes, erasure and preserved cleared screens", () => {
  const renderer = createTerminalTextRenderer();
  const formatLine = (line, timestamp) => line ? `[${timestamp}] ${line}` : line;
  renderer.feed("before tui\n", 89);
  renderer.feed("\x1b[H\x1b[2Jframe one\n", 389);
  renderer.feed("\x1b[H\x1b[2Jframe two\n", 489);
  const expected = "[89] before tui\n\n[389] frame one\n\n[489] frame two";
  assert.equal(renderer.toString({ includePendingClearedScreen: true, formatLine }), expected);
  renderer.finish();
  assert.equal(renderer.toString({ formatLine }), expected);
  assert.equal(renderer.toHtmlContent({ formatLine }), expected);
});

test("line timestamps track split ANSI writes and partial line erasure", () => {
  const renderer = createTerminalTextRenderer();
  const formatLine = (line, timestamp) => line ? `[${timestamp}] ${line}` : line;
  renderer.feed("unchanged\r\nlong tail", 89);
  renderer.feed("\r\x1b[", 389);
  renderer.feed("31mshort\x1b[K", 489);
  assert.equal(renderer.toString({ formatLine }), "[89] unchanged\n[489] short");
  assert.match(renderer.toHtmlContent({ formatLine }), /\[489\] <span[^>]*>short<\/span>/);
});

test("no-op line erasure preserves the output timestamp", () => {
  const renderer = createTerminalTextRenderer();
  const formatLine = (line, timestamp) => line ? `[${timestamp}] ${line}` : line;
  renderer.feed("completed", 1000);
  renderer.feed("\x1b[K", 9000);
  assert.equal(renderer.toString({ formatLine }), "[1000] completed");
  renderer.feed("\r\x1b[4C\x1b[K", 10000);
  assert.equal(renderer.toString({ formatLine }), "[10000] comp");
});

test("erasing styled spaces updates the visible line timestamp", () => {
  const renderer = createTerminalTextRenderer();
  const formatLine = (line, timestamp) => line ? `[${timestamp}] ${line}` : line;
  renderer.feed("\x1b[41m   \x1b[0mtext", 1000);
  assert.match(renderer.toHtmlContent({ formatLine }), /background-color/);
  renderer.feed("\r\x1b[2C\x1b[1K", 9000);
  assert.equal(renderer.toHtmlContent({ formatLine }), "[9000]    text");
});

test("cells share style snapshots without recoloring earlier output on SGR changes", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("ab\x1b[31mcd\x1b[1mef\x1b[0mgh");
  const cells = renderer.lines[0];
  assert.equal(cells[0].style, cells[1].style);
  assert.equal(cells[2].style, cells[3].style);
  assert.notEqual(cells[1].style, cells[2].style);
  assert.notEqual(cells[3].style, cells[4].style);
  assert.equal(renderer.toString(), "abcdefgh");
  assert.equal(renderer.toHtmlContent(), 'ab<span style="color: var(--ansi-1, #cd3131)">cd</span><span style="color: var(--ansi-1, #cd3131); font-weight: 700">ef</span>gh');
});

test("SGR attribute and color resets leave previous snapshots unchanged", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[1;3;4;7;38;5;196;48;2;1;2;3mA");
  const snapshot = renderer.lines[0][0].style;
  const original = { ...snapshot };
  renderer.feed("\x1b[22;23;24;27;39;49mB\x1b[0;32;1mC\x1b[mD");
  assert.deepEqual(snapshot, original);
  assert.deepEqual(original, { fg: "#ff0000", bg: "#010203", bold: true, italic: true, underline: true, inverse: true });
  assert.deepEqual(renderer.lines[0][1].style, { fg: null, bg: null, bold: false, italic: false, underline: false, inverse: false });
  assert.equal(renderer.toString(), "ABCD");
  assert.equal(renderer.toHtmlContent(), '<span style="color: #010203; background-color: #ff0000; font-weight: 700; font-style: italic; text-decoration: underline">A</span>B<span style="color: var(--ansi-2, #0dbc79); font-weight: 700">C</span>D');
});

test("cursor overwrites and erasure do not mutate adjacent shared styles", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("\x1b[31mabcd\r\x1b[32mX\x1b[3G\x1b[0mY");
  assert.equal(renderer.toString(), "XbYd");
  assert.equal(renderer.toHtmlContent(), '<span style="color: var(--ansi-2, #0dbc79)">X</span><span style="color: var(--ansi-1, #cd3131)">b</span>Y<span style="color: var(--ansi-1, #cd3131)">d</span>');
  renderer.feed("\x1b[1K");
  assert.equal(renderer.toHtmlContent(), "");
});

test("pending cleared-screen clones share immutable styles but retain independent cells", () => {
  const renderer = createTerminalTextRenderer();
  renderer.feed("first\x1b[H\x1b[2J\x1b[31mold", 10);
  const activeLine = renderer.lines.at(-1);
  renderer.feed("\x1b[H\x1b[2J");
  const savedLine = renderer.pendingClearedScreen.lines[0];
  assert.notEqual(savedLine[0], activeLine[0]);
  assert.equal(savedLine[0].style, activeLine[0].style);
  assert.equal(savedLine.timestamp, 10);
  renderer.feed("\x1b[32mnew", 20);
  assert.equal(savedLine[0].style.fg, "var(--ansi-1, #cd3131)");
  assert.equal(renderer.toString({ includePendingClearedScreen: true }), "first\nold\n\nnew");
  assert.equal(renderer.toHtmlContent({ includePendingClearedScreen: true }), 'first\n<span style="color: var(--ansi-1, #cd3131)">old</span>\n\n<span style="color: var(--ansi-2, #0dbc79)">new</span>');
});

test("preserveClearedScreens commits pending ED2 history before subsequent display clears", () => {
  const input = "old\r\n\x1b[2Jone\r\n\x1b[2J\x1b[Htwo\r\n\x1b[2J\x1b[Hthree\r\n\x1b[2J\x1b[Hfour\r\n";

  const fullRenderer = createTerminalTextRenderer({ preserveClearedScreens: true });
  fullRenderer.feed(input);
  assert.equal(fullRenderer.finish(), "old\n\none\n\ntwo\n\nthree\n\nfour");

  const replayRenderer = createTerminalTextRenderer({ preserveClearedScreens: true });
  replayRenderer.feed(input);
  const drained = replayRenderer.drainReplayAnsi().map((segment) => segment.text);
  const tail = replayRenderer.finishReplayAnsi();
  const combined = `${drained.join("\r\n")}\r\n${tail}`;
  assert.equal(terminalDataToPlainText(combined), "old\n\none\n\ntwo\n\nthree\n\nfour");
});

test("successive home + ED0 honors preserveClearedScreens without changing default TUI dedup", () => {
  const input = "\x1b[2Jone\n\x1b[H\x1b[Jtwo\n\x1b[H\x1b[Jthree\n";

  // Default renderer keeps TUI-style home+ED0 deduplication.
  assert.equal(terminalDataToPlainText(input), "one\n\nthree");
  const defaultRenderer = createTerminalTextRenderer();
  defaultRenderer.feed(input);
  assert.equal(defaultRenderer.finish(), "one\n\nthree");

  // preserveClearedScreens commits intermediate home+ED0 screens like ED2.
  const preservingRenderer = createTerminalTextRenderer({ preserveClearedScreens: true });
  preservingRenderer.feed(input);
  assert.equal(preservingRenderer.finish(), "one\n\ntwo\n\nthree");

  const replayRenderer = createTerminalTextRenderer({ preserveClearedScreens: true });
  replayRenderer.feed(input);
  const drained = replayRenderer.drainReplayAnsi().map((segment) => segment.text);
  const tail = replayRenderer.finishReplayAnsi();
  const combined = `${drained.join("\r\n")}\r\n${tail}`;
  assert.equal(terminalDataToPlainText(combined), "one\n\ntwo\n\nthree");
});

test("maxBufferedCells bounds newline-free live virtual screen during feed and keeps cursor consistent", () => {
  const cap = 1000;
  const renderer = createTerminalTextRenderer({
    preserveClearedScreens: true,
    maxBufferedCells: cap,
  });

  renderer.feed(`\x1b[2J${"a".repeat(cap * 25)}END\b!`);
  const rawCellCount = renderer.lines.reduce((sum, line) => sum + line.length, 0);
  assert.equal(renderer.getBufferedCellCount(), rawCellCount);
  assert.equal(rawCellCount <= cap, true);
  assert.equal(renderer.col <= cap, true);

  // Subsequent writes, drain, and finish remain consistent and never throw.
  renderer.feed("\r\nnext");
  assert.equal(renderer.getBufferedCellCount() <= cap, true);
  assert.doesNotThrow(() => renderer.drainReplayAnsi({ maxBufferedCells: cap }));
  assert.equal(renderer.getBufferedCellCount() <= cap, true);
  const finished = renderer.finishReplayAnsi();
  assert.equal(finished.includes("EN!\r\nnext"), true);
  assert.equal(renderer.getBufferedCellCount(), 0);
});

test("maxBufferedCells handles wide-char boundaries, huge column jumps, and drainReplayAnsi caps", () => {
  const cap = 32;
  const wideRenderer = createTerminalTextRenderer({ maxBufferedCells: cap });
  wideRenderer.feed(`\x1b[2J${"\u754c".repeat(100)}Z`);
  assert.equal(wideRenderer.getBufferedCellCount() <= cap, true);
  assert.equal(wideRenderer.lines[wideRenderer.row][0]?.continuation, undefined);
  assert.equal(wideRenderer.finish().endsWith("\u754cZ"), true);

  const jumpRenderer = createTerminalTextRenderer({ maxBufferedCells: cap });
  jumpRenderer.feed("\x1b[2J\x1b[2000000Gx");
  assert.equal(jumpRenderer.getBufferedCellCount() <= cap, true);
  assert.equal(jumpRenderer.finish().endsWith("x"), true);

  const drainBounded = createTerminalTextRenderer({ preserveClearedScreens: true });
  drainBounded.feed(`\x1b[2J${"b".repeat(500)}TAIL`);
  assert.equal(drainBounded.getBufferedCellCount(), 504);
  drainBounded.drainReplayAnsi({ maxBufferedCells: 64 });
  assert.equal(drainBounded.getBufferedCellCount() <= 64, true);
  assert.equal(drainBounded.finishReplayAnsi().endsWith("TAIL"), true);
});

test("clamps pathological CUP/CUD/VPA row jumps and empty-row floods before allocation when bounded", () => {
  const capCells = 100_000;
  const capLines = 1000;
  const payloads = [
    "\x1b[2J\x1b[100000000;1Hhi",
    "\x1bc\x1b[100000000;1Hhi",
    "\x1b[2J\x1b[100000000Bhi",
    "\x1b[2J\x1b[100000000Ehi",
    "\x1b[2J\x1b[100000000dhi",
    "\x1b[2J\x1b[100000000ehi",
    `\x1b[2J${"\n".repeat(5_000)}hi`,
  ];

  for (const payload of payloads) {
    const start = Date.now();
    const renderer = createTerminalTextRenderer({
      preserveClearedScreens: true,
      maxBufferedCells: capCells,
    });
    assert.doesNotThrow(() => renderer.feed(payload));
    const elapsedMs = Date.now() - start;
    assert.equal(elapsedMs < 2000, true);
    assert.equal(renderer.lines.length <= capLines, true);
    assert.equal(renderer.getBufferedLineCount() <= capLines, true);
    assert.equal(renderer.getBufferedCellCount() <= capCells, true);
    const out = renderer.drainReplayAnsi().map((s) => s.text).join("") + renderer.finishReplayAnsi();
    assert.equal(out.endsWith("hi"), true);
  }
});

test("spills completed lines during feed instead of discarding them under maxBufferedCells", () => {
  const capCells = 100_000;
  const lineCount = 900;
  const padding = "x".repeat(140);
  const makeLine = (i) => `line-${String(i).padStart(4, "0")}-${padding}`;

  // Incremental feed + drainReplayAnsi (one line per feed, matching Codex repro).
  const incremental = createTerminalTextRenderer({
    preserveClearedScreens: true,
    maxBufferedLines: 1000,
    maxBufferedCells: capCells,
  });
  incremental.feed("\x1b[2J");
  let incrementalAnsi = "";
  let drainedDuringFeed = false;
  for (let i = 0; i < lineCount; i += 1) {
    incremental.feed(`${makeLine(i)}\r\n`);
    assert.equal(incremental.getBufferedCellCount() <= capCells, true);
    const segments = incremental.drainReplayAnsi({
      maxBufferedLines: 1000,
      maxBufferedCells: capCells,
    });
    if (segments.length > 0) {
      drainedDuringFeed = true;
      incrementalAnsi += segments.map((s) => s.text).join("");
    }
    assert.equal(incremental.getBufferedCellCount() <= capCells, true);
    assert.equal(incremental.lines.length <= 1000, true);
  }
  incrementalAnsi += incremental.finishReplayAnsi();
  assert.equal(drainedDuringFeed, true);
  const incrementalLines = terminalDataToPlainText(incrementalAnsi).split("\n");
  assert.equal(incrementalLines.length, lineCount);
  assert.equal(incrementalLines[0], makeLine(0));
  assert.equal(incrementalLines[336], makeLine(336));
  assert.equal(incrementalLines[337], makeLine(337));
  assert.equal(incrementalLines[lineCount - 1], makeLine(lineCount - 1));

  // Single large feed() must spill during ingest and preserve all lines on finish() / finishReplayAnsi().
  const bulkInput = `\x1b[2J${Array.from({ length: lineCount }, (_, i) => `${makeLine(i)}\r\n`).join("")}`;

  const finishPlainRenderer = createTerminalTextRenderer({
    preserveClearedScreens: true,
    maxBufferedCells: capCells,
  });
  finishPlainRenderer.feed(bulkInput);
  assert.equal(finishPlainRenderer.getBufferedCellCount() <= capCells, true);
  assert.equal(finishPlainRenderer.lines.length <= 1000, true);
  const plainLines = finishPlainRenderer.finish().split("\n");
  assert.equal(plainLines.length, lineCount);
  assert.equal(plainLines[0], makeLine(0));
  assert.equal(plainLines[lineCount - 1], makeLine(lineCount - 1));

  const finishAnsiRenderer = createTerminalTextRenderer({
    preserveClearedScreens: true,
    maxBufferedCells: capCells,
  });
  finishAnsiRenderer.feed(bulkInput);
  assert.equal(finishAnsiRenderer.getBufferedCellCount() <= capCells, true);
  const ansiLines = terminalDataToPlainText(finishAnsiRenderer.finishReplayAnsi()).split("\n");
  assert.equal(ansiLines.length, lineCount);
  assert.equal(ansiLines[0], makeLine(0));
  assert.equal(ansiLines[lineCount - 1], makeLine(lineCount - 1));
});
