"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const { JSDOM } = require("jsdom");
const {
  EXPECTED_VERSIONS,
  PATCHES,
  patchXtermSource,
  patchInstalledXterm,
} = require("./patch-xterm-color-scheme-updates.cjs");

const REPO_ROOT = path.resolve(__dirname, "..");
const DARK_THEME = { background: "#000000", foreground: "#ffffff" };
const DARK_THEME_ALT = { background: "#111111", foreground: "#eeeeee" };
const LIGHT_THEME = { background: "#ffffff", foreground: "#000000" };
const LIGHT_THEME_ALT = { background: "#f5f5f5", foreground: "#111111" };

for (const patch of PATCHES) {
  test(`${patch.file}: ${patch.original.slice(0, 24)} patches once and rejects drift`, () => {
    const first = patchXtermSource(`before;${patch.original}after`, patch);
    assert.equal(first.changed, true);
    assert.equal(first.source, `before;${patch.replacement}after`);
    assert.deepEqual(patchXtermSource(first.source, patch), { source: first.source, changed: false });
    for (const source of [
      "upstream changed",
      patch.original.repeat(2),
      patch.replacement.repeat(2),
      patch.replacement + patch.original,
    ]) {
      assert.throws(() => patchXtermSource(source, patch), /unexpected color-scheme-updates patch shape/);
    }
  });
}

function fixture(t) {
  const root = fs.mkdtempSync(path.resolve(__dirname, "../node_modules/.color-scheme-updates-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const base = path.join(root, "node_modules/@xterm/xterm");
  fs.mkdirSync(path.join(base, "lib"), { recursive: true });
  fs.writeFileSync(path.join(base, "package.json"), JSON.stringify({ version: EXPECTED_VERSIONS.xterm }));
  for (const file of new Set(PATCHES.map((p) => p.file))) {
    const content = PATCHES.filter((p) => p.file === file).map((p) => p.original).join("\n");
    fs.writeFileSync(path.join(root, "node_modules/@xterm", file), content);
  }
  const cache = path.join(root, "node_modules/.vite");
  fs.mkdirSync(cache);
  return { root, base, cache };
}

test("install patches both xterm bundles, invalidates Vite cache, and is idempotent", (t) => {
  const { root, cache } = fixture(t);
  assert.deepEqual(patchInstalledXterm(root), { changed: PATCHES.length, checked: PATCHES.length });
  assert.equal(fs.existsSync(cache), false);
  for (const patch of PATCHES) {
    const content = fs.readFileSync(path.join(root, "node_modules/@xterm", patch.file), "utf8");
    assert.ok(content.includes(patch.replacement));
  }
  fs.mkdirSync(cache);
  assert.deepEqual(patchInstalledXterm(root), { changed: 0, checked: PATCHES.length });
  assert.equal(fs.existsSync(cache), true, "unchanged bundles keep the cache");
});

test("install fails closed on a changed xterm version before writing anything", (t) => {
  const { root, base, cache } = fixture(t);
  const files = ["lib/xterm.js", "lib/xterm.mjs"];
  const originals = files.map((file) => fs.readFileSync(path.join(base, file), "utf8"));
  fs.writeFileSync(path.join(base, "package.json"), JSON.stringify({ version: "future" }));
  assert.throws(() => patchInstalledXterm(root), /unsupported @xterm\/xterm version/);
  files.forEach((file, index) => {
    assert.equal(fs.readFileSync(path.join(base, file), "utf8"), originals[index]);
  });
  assert.equal(fs.existsSync(cache), true);
});

test("install validates every patch across both bundles before writing either", (t) => {
  const { root, base, cache } = fixture(t);
  const cjs = path.join(base, "lib/xterm.js");
  const esm = path.join(base, "lib/xterm.mjs");
  const original = fs.readFileSync(cjs, "utf8");
  const drifted = fs.readFileSync(esm, "utf8").replace(PATCHES.at(-1).original, "upstream changed");
  fs.writeFileSync(esm, drifted);
  assert.throws(() => patchInstalledXterm(root), /unexpected color-scheme-updates patch shape/);
  assert.equal(fs.readFileSync(cjs, "utf8"), original);
  assert.equal(fs.readFileSync(esm, "utf8"), drifted);
  assert.equal(fs.existsSync(cache), true);
});

test("installed @xterm/xterm bundles are cleanly patched and idempotent", () => {
  assert.deepEqual(patchInstalledXterm(REPO_ROOT), { changed: 0, checked: PATCHES.length });
});

function setupDom(t) {
  const dom = new JSDOM("<!doctype html><html><body><div id=\"terminal\"></div></body></html>", {
    pretendToBeVisual: true,
  });
  dom.window.matchMedia = () => ({
    matches: false,
    addListener() {},
    removeListener() {},
    addEventListener() {},
    removeEventListener() {},
  });
  dom.window.HTMLCanvasElement.prototype.getContext = () => ({
    save() {},
    restore() {},
    clearRect() {},
    fillRect() {},
    fillText() {},
    measureText: () => ({ width: 8 }),
    scale() {},
    translate() {},
    beginPath() {},
    moveTo() {},
    lineTo() {},
    stroke() {},
    rect() {},
    clip() {},
  });

  const globalsToPatch = {
    window: dom.window,
    document: dom.window.document,
    self: dom.window,
    Element: dom.window.Element,
    HTMLElement: dom.window.HTMLElement,
    HTMLCanvasElement: dom.window.HTMLCanvasElement,
    Node: dom.window.Node,
    CSSStyleDeclaration: dom.window.CSSStyleDeclaration,
    getComputedStyle: dom.window.getComputedStyle,
    requestAnimationFrame: (cb) => setTimeout(cb, 0),
    cancelAnimationFrame: (id) => clearTimeout(id),
    matchMedia: dom.window.matchMedia,
  };
  const saved = new Map();
  for (const [key, value] of Object.entries(globalsToPatch)) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value,
    });
  }

  t.after(() => {
    dom.window.close();
    for (const [key, descriptor] of saved) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
  });

  return dom;
}

function writeAsync(term, data) {
  return new Promise((resolve) => term.write(data, resolve));
}

async function createTerminal(format, t, theme = DARK_THEME) {
  const dom = setupDom(t);
  const file = path.resolve(REPO_ROOT, `node_modules/@xterm/xterm/lib/xterm.${format}`);
  const { Terminal } = format === "js" ? require(file) : await import(pathToFileURL(file).href);
  const term = new Terminal({ theme });
  const received = [];
  term.onData((data) => received.push(data));
  term.open(dom.window.document.getElementById("terminal"));
  t.after(() => term.dispose());
  return { term, received };
}

for (const format of ["js", "mjs"]) {
  test(`${format}: mode 2031 ignores OSC 12/112, OSC 4/104, and same-polarity theme updates`, async (t) => {
    const { term, received } = await createTerminal(format, t, DARK_THEME);
    await writeAsync(term, "\x1b[?2031h");

    // OSC 12 (set cursor color) and OSC 112 (reset cursor color)
    await writeAsync(term, "\x1b]12;#ff0000\x07\x1b]112\x07");
    // OSC 4 (set ANSI palette) and OSC 104 (reset ANSI palette)
    await writeAsync(term, "\x1b]4;1;#ff0000\x07\x1b]104;1\x07");
    // Re-applying identical or same-polarity dark theme
    term.options.theme = { ...DARK_THEME };
    term.options.theme = { ...DARK_THEME_ALT };
    assert.deepEqual(received, []);

    // Switch to light theme -> emits light polarity (2)
    term.options.theme = { ...LIGHT_THEME };
    assert.deepEqual(received, ["\x1b[?997;2n"]);
    received.length = 0;

    // OSC 12/112 and same-polarity light theme updates emit nothing
    await writeAsync(term, "\x1b]12;#0000ff\x07\x1b]112\x07");
    term.options.theme = { ...LIGHT_THEME };
    term.options.theme = { ...LIGHT_THEME_ALT };
    assert.deepEqual(received, []);

    // Switch back to dark theme -> emits dark polarity (1)
    term.options.theme = { ...DARK_THEME };
    assert.deepEqual(received, ["\x1b[?997;1n"]);
  });

  test(`${format}: explicit CSI ? 996 n query always reports current color scheme`, async (t) => {
    const { term, received } = await createTerminal(format, t, DARK_THEME);

    // Mode 2031 disabled: explicit query still reports dark (1)
    await writeAsync(term, "\x1b[?996n");
    await writeAsync(term, "\x1b[?996n");
    assert.deepEqual(received, ["\x1b[?997;1n", "\x1b[?997;1n"]);
    received.length = 0;

    // Mode 2031 enabled: explicit query still reports unconditionally
    await writeAsync(term, "\x1b[?2031h");
    await writeAsync(term, "\x1b[?996n");
    assert.deepEqual(received, ["\x1b[?997;1n"]);
    received.length = 0;

    // Switch to light theme (emits once) then explicit query still reports light (2)
    term.options.theme = { ...LIGHT_THEME };
    await writeAsync(term, "\x1b[?996n");
    assert.deepEqual(received, ["\x1b[?997;2n", "\x1b[?997;2n"]);
  });

  test(`${format}: theme change while mode 2031 is disabled updates tracked polarity without stale report`, async (t) => {
    const { term, received } = await createTerminal(format, t, DARK_THEME);

    // Change from dark -> light while mode 2031 is off: no emission, tracked polarity becomes 2
    term.options.theme = { ...LIGHT_THEME };
    assert.deepEqual(received, []);

    // Enable mode 2031 and receive OSC 12 + OSC 112: polarity is still 2, so no stale report
    await writeAsync(term, "\x1b[?2031h\x1b]12;#00ff00\x07\x1b]112\x07");
    assert.deepEqual(received, []);

    // Subsequent real polarity flip (light -> dark) reports 1
    term.options.theme = { ...DARK_THEME };
    assert.deepEqual(received, ["\x1b[?997;1n"]);
  });
}
