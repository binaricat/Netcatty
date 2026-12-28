import assert from "node:assert/strict";
import test from "node:test";
import xterm from "@xterm/xterm";

import {
  canPreserveTopAnchoredScrollRegion,
  installScrollRegionScrollbackHandlers,
  scrollTopAnchoredRegionIntoScrollback,
} from "./preserveScrollRegionScrollback.ts";

const { Terminal } = xterm;

const writeTerminal = (term: InstanceType<typeof Terminal>, data: string): Promise<void> =>
  new Promise((resolve) => term.write(data, resolve));

const getScrollbackLines = (term: InstanceType<typeof Terminal>): string[] =>
  Array.from({ length: term.buffer.active.baseY }, (_, row) =>
    term.buffer.active.getLine(row)?.translateToString(true) ?? ""
  );

const getViewportLines = (term: InstanceType<typeof Terminal>): string[] =>
  Array.from({ length: term.rows }, (_, row) =>
    term.buffer.active.getLine(term.buffer.active.baseY + row)?.translateToString(true) ?? ""
  );

test("CSI S preserves scrolled lines into real xterm scrollback while keeping a pinned bottom status bar intact", async () => {
  const term = new Terminal({ cols: 40, rows: 5, scrollback: 100 });
  const disposable = installScrollRegionScrollbackHandlers(term);

  try {
    // Draw a pinned bottom status bar on row 5, set DECSTBM 1..4, fill rows 1..4, then scroll via CSI S.
    await writeTerminal(
      term,
      "\x1b[5;1Hctrl+b:session(1/0)\x1b[1;4r\x1b[1;1Hline-1\x1b[2;1Hline-2\x1b[3;1Hline-3\x1b[4;1Hline-4",
    );
    assert.equal(term.buffer.active.baseY, 0);

    await writeTerminal(term, "\x1b[1S\x1b[4;1Hline-5\x1b[2S\x1b[3;1Hline-6\x1b[4;1Hline-7");
    assert.deepEqual(getScrollbackLines(term), ["line-1", "line-2", "line-3"]);
    assert.deepEqual(getViewportLines(term), [
      "line-4",
      "line-5",
      "line-6",
      "line-7",
      "ctrl+b:session(1/0)",
    ]);
  } finally {
    disposable.dispose();
    term.dispose();
  }
});

test("CSI S preserves full-screen scrollback on a real xterm terminal", async () => {
  const term = new Terminal({ cols: 20, rows: 4, scrollback: 100 });
  const disposable = installScrollRegionScrollbackHandlers(term);

  try {
    await writeTerminal(term, "\x1b[1;1Ha\x1b[2;1Hb\x1b[3;1Hc\x1b[4;1Hd\x1b[S");
    assert.deepEqual(getScrollbackLines(term), ["a"]);
    assert.deepEqual(getViewportLines(term), ["b", "c", "d", ""]);
  } finally {
    disposable.dispose();
    term.dispose();
  }
});

test("CSI M at row 0 inside a partial bottom-margin scroll region preserves scrollback and keeps status bar pinned", async () => {
  const term = new Terminal({ cols: 40, rows: 5, scrollback: 100 });
  const disposable = installScrollRegionScrollbackHandlers(term);

  try {
    await writeTerminal(
      term,
      "\x1b[5;1Hctrl+b:session(1/0)\x1b[1;4r\x1b[1;1Hline-1\x1b[2;1Hline-2\x1b[3;1Hline-3\x1b[4;1Hline-4",
    );
    await writeTerminal(term, "\x1b[1;3H\x1b[1M");
    assert.deepEqual(getScrollbackLines(term), ["line-1"]);
    assert.deepEqual(getViewportLines(term), [
      "line-2",
      "line-3",
      "line-4",
      "",
      "ctrl+b:session(1/0)",
    ]);
    assert.equal(term.buffer.active.cursorX, 0);
  } finally {
    disposable.dispose();
    term.dispose();
  }
});

test("CSI M does not push to scrollback on full-screen normal buffer or non-zero cursor rows", async () => {
  const term = new Terminal({ cols: 20, rows: 4, scrollback: 100 });
  const disposable = installScrollRegionScrollbackHandlers(term);

  try {
    await writeTerminal(term, "\x1b[1;1Ha\x1b[2;1Hb\x1b[3;1Hc\x1b[4;1Hd\x1b[1;1H\x1b[1M");
    assert.equal(term.buffer.active.baseY, 0);

    await writeTerminal(term, "\x1b[1;3r\x1b[2;1H\x1b[1M");
    assert.equal(term.buffer.active.baseY, 0);
  } finally {
    disposable.dispose();
    term.dispose();
  }
});

test("alternate screen, non-zero scrollTop, and zero-scrollback buffers fall through to xterm defaults", async () => {
  const alt = new Terminal({ cols: 20, rows: 5, scrollback: 100 });
  const altDisposable = installScrollRegionScrollbackHandlers(alt);
  try {
    await writeTerminal(alt, "\x1b[?1049h\x1b[1;4r\x1b[1;1Halt-1\x1b[1S");
    assert.equal(alt.buffer.active.type, "alternate");
    assert.equal(alt.buffer.active.baseY, 0);
    assert.equal(alt.buffer.normal.baseY, 0);
  } finally {
    altDisposable.dispose();
    alt.dispose();
  }

  const subRegion = new Terminal({ cols: 20, rows: 5, scrollback: 100 });
  const subDisposable = installScrollRegionScrollbackHandlers(subRegion);
  try {
    await writeTerminal(subRegion, "\x1b[2;4r\x1b[2;1Hmid\x1b[1S");
    assert.equal(subRegion.buffer.active.baseY, 0);
    assert.equal(canPreserveTopAnchoredScrollRegion(subRegion), false);
  } finally {
    subDisposable.dispose();
    subRegion.dispose();
  }

  const noScrollback = new Terminal({ cols: 20, rows: 5, scrollback: 0 });
  try {
    await writeTerminal(noScrollback, "\x1b[1;4r");
    assert.equal(scrollTopAnchoredRegionIntoScrollback(noScrollback, 1), false);
  } finally {
    noScrollback.dispose();
  }
});
