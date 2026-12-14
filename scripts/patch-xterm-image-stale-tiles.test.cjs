"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const { EXPECTED_VERSION, PATCHES, patchImageSource, patchInstalledImage } = require("./patch-xterm-image-stale-tiles.cjs");

for (const patch of PATCHES) {
  test(`${patch.file}: ${patch.original.slice(0, 24)} patches once and rejects drift`, () => {
    const first = patchImageSource(`before;${patch.original}after`, patch);
    assert.equal(first.changed, true);
    assert.equal(first.source, `before;${patch.replacement}after`);
    assert.deepEqual(patchImageSource(first.source, patch), { source: first.source, changed: false });
    for (const source of ["upstream changed", patch.original.repeat(2), patch.replacement.repeat(2), patch.original + patch.replacement]) {
      assert.throws(() => patchImageSource(source, patch), /unexpected image-stale-tiles patch shape/);
    }
  });
}

function fixture(t) {
  const root = fs.mkdtempSync(path.resolve(__dirname, "../node_modules/.image-stale-tiles-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const base = path.join(root, "node_modules/@xterm/addon-image");
  fs.mkdirSync(path.join(base, "lib"), { recursive: true });
  fs.writeFileSync(path.join(base, "package.json"), JSON.stringify({ version: EXPECTED_VERSION }));
  for (const file of new Set(PATCHES.map(p => p.file))) {
    fs.writeFileSync(path.join(base, file), PATCHES.filter(p => p.file === file).map(p => p.original).join("\n"));
  }
  const cache = path.join(root, "node_modules/.vite");
  fs.mkdirSync(cache);
  return { root, base, cache };
}

test("install patches both bundles, invalidates Vite cache and is idempotent", t => {
  const { root, base, cache } = fixture(t);
  assert.deepEqual(patchInstalledImage(root), { changed: 8, checked: 8 });
  assert.equal(fs.existsSync(cache), false);
  for (const patch of PATCHES) assert.ok(fs.readFileSync(path.join(base, patch.file), "utf8").includes(patch.replacement));
  fs.mkdirSync(cache);
  assert.deepEqual(patchInstalledImage(root), { changed: 0, checked: 8 });
  assert.equal(fs.existsSync(cache), true, "unchanged bundles keep the cache");
});

test("install fails closed on a changed version before writing anything", t => {
  const { root, base, cache } = fixture(t);
  const files = ["lib/addon-image.js", "lib/addon-image.mjs"];
  const originals = files.map(file => fs.readFileSync(path.join(base, file), "utf8"));
  fs.writeFileSync(path.join(base, "package.json"), JSON.stringify({ version: "future" }));
  assert.throws(() => patchInstalledImage(root), /unsupported @xterm\/addon-image version/);
  files.forEach((file, index) => assert.equal(fs.readFileSync(path.join(base, file), "utf8"), originals[index]));
  assert.equal(fs.existsSync(cache), true);
});

test("install validates every patch in both bundles before writing either", t => {
  const { root, base, cache } = fixture(t);
  const cjs = path.join(base, "lib/addon-image.js");
  const esm = path.join(base, "lib/addon-image.mjs");
  const original = fs.readFileSync(cjs, "utf8");
  const drifted = fs.readFileSync(esm, "utf8").replace(PATCHES.at(-1).original, "upstream changed");
  fs.writeFileSync(esm, drifted);
  assert.throws(() => patchInstalledImage(root), /unexpected image-stale-tiles patch shape/);
  assert.equal(fs.readFileSync(cjs, "utf8"), original);
  assert.equal(fs.readFileSync(esm, "utf8"), drifted);
  assert.equal(fs.existsSync(cache), true);
});

// Exercise the shipped protocol storage controllers, ImageStorage.render and
// canvas draw calls. Text writes are modeled by clearing HAS_EXTENDED while
// retaining the sparse tile entry, matching xterm's space/text write behavior.
const HAS_EXTENDED = 0x10000000;

function canvas(width, height) {
  const calls = [];
  const element = { width, height, calls, remove() {} };
  element.getContext = () => ({ canvas: element, drawImage: (...args) => calls.push(args), clearRect() {} });
  return element;
}

function setup(ImageAddon, t, protocol, layer = "top") {
  const originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  globalThis.window = {};
  t.after(() => {
    if (originalWindow) Object.defineProperty(globalThis, "window", originalWindow);
    else delete globalThis.window;
  });
  const event = () => ({ dispose() {} });
  const cols = 6, rows = 3;
  const lines = Array.from({ length: rows }, () => ({
    _data: new Uint32Array(cols * 3), _extendedAttrs: {},
    getBg(x) { return this._data[x * 3 + 2]; },
  }));
  const buffer = { x: 0, y: 0, ybase: 0, ydisp: 0, lines: { get: y => lines[y], length: rows } };
  const term = {
    cols, rows, dimensions: { css: { cell: { width: 10, height: 20 }, canvas: { width: 60, height: 60 } } },
    _core: {
      cols, open() {}, buffer,
      _coreBrowserService: { window: { document: { createElement: () => canvas(0, 0) } } },
      optionsService: { onOptionChange: event },
      _inputHandler: {
        onRequestReset: event, _dirtyRowTracker: { markDirty() {} }, lineFeed: () => buffer.y++,
        _parser: { registerDcsHandler: event, registerOscHandler: event, registerApcHandler: event },
      },
    },
    parser: { registerCsiHandler: event, registerEscHandler: event },
    buffer: { active: { type: "alternate" }, onBufferChange: event },
    onRender: event, onResize: event,
    registerMarker: () => ({ onDispose() {}, dispose() {} }),
  };
  const addon = new ImageAddon({
    enableSizeReports: false,
    sixelSupport: protocol === "sixel", iipSupport: protocol === "iip", kittySupport: protocol === "kitty",
  });
  addon.activate(term);
  t.after(() => addon.dispose());
  const storage = addon._storage;
  const output = canvas(60, 60);
  addon._renderer._layers.set(layer, output.getContext("2d"));
  const placeholders = [];
  addon._renderer.drawPlaceholder = (...args) => placeholders.push(args);
  const place = (width = 4, height = 1) => {
    const image = canvas(width * 10, height * 20);
    const handler = addon._handlers.get(protocol);
    if (protocol === "kitty") handler._kittyStorage.addImage(1, image, true, layer, layer === "bottom" ? -1 : 0);
    else handler._storage.addImage(image);
    const id = storage._lastId;
    return { id, spec: storage._images.get(id) };
  };
  const overwrite = (row, col, text = " ") => {
    lines[row]._data[col * 3] = text.charCodeAt(0);
    lines[row]._data[col * 3 + 2] &= ~HAS_EXTENDED;
    assert.ok(lines[row]._extendedAttrs[col], "text overwrite leaves the stale tile entry");
  };
  const render = () => {
    output.calls.length = 0;
    placeholders.length = 0;
    storage.render({ start: 0, end: rows - 1 });
    return output.calls.map(([, sx, sy, width, height, x, y]) => ({ sx, sy, width, height, x, y }));
  };
  return { storage, buffer, place, overwrite, render, placeholders };
}

for (const format of ["js", "mjs"]) {
  const loadAddon = async () => {
    const file = path.resolve(__dirname, `../node_modules/@xterm/addon-image/lib/addon-image.${format}`);
    return format === "js" ? require(file) : import(pathToFileURL(file).href);
  };

  for (const protocol of ["sixel", "iip"]) {
    test(`${format}: ${protocol} disappears after space or text overwrite`, async t => {
      const { ImageAddon } = await loadAddon();
      const { place, overwrite, render, placeholders } = setup(ImageAddon, t, protocol);
      const { spec } = place();
      assert.equal(spec.kitty, undefined, "top/0 does not identify Kitty");
      assert.deepEqual(render(), [{ sx: 0, sy: 0, width: 40, height: 20, x: 0, y: 0 }], "flagged tiles still draw");
      for (let col = 0; col < 4; col++) overwrite(0, col, col % 2 ? "x" : " ");
      assert.deepEqual(render(), []);
      assert.deepEqual(placeholders, []);
    });
  }

  test(`${format}: smaller image evicts the overwritten image without stale placeholders`, async t => {
    const { ImageAddon } = await loadAddon();
    const { storage, buffer, place, overwrite, render, placeholders } = setup(ImageAddon, t, "sixel");
    const old = place(4, 2);
    for (let row = 0; row < 2; row++) for (let col = 0; col < 4; col++) overwrite(row, col);
    buffer.x = buffer.y = 0;
    const small = place(2, 1);
    assert.equal(storage._images.has(old.id), false, "alternate-screen recount evicts the old spec");
    assert.equal(storage._images.has(small.id), true, "keep a live image so render scans stale cells");
    assert.deepEqual(render(), [{ sx: 0, sy: 0, width: 20, height: 20, x: 0, y: 0 }]);
    assert.deepEqual(placeholders, []);
  });

  test(`${format}: partially overwritten SIXEL row draws only flagged tiles`, async t => {
    const { ImageAddon } = await loadAddon();
    const { place, overwrite, render, placeholders } = setup(ImageAddon, t, "sixel");
    place();
    overwrite(0, 1);
    assert.deepEqual(render(), [
      { sx: 0, sy: 0, width: 10, height: 20, x: 0, y: 0 },
      { sx: 20, sy: 0, width: 20, height: 20, x: 20, y: 0 },
    ]);
    assert.deepEqual(placeholders, []);
  });

  test(`${format}: flagged tiles of a missing spec still draw placeholders`, async t => {
    const { ImageAddon } = await loadAddon();
    const { storage, buffer, place, overwrite, render, placeholders } = setup(ImageAddon, t, "iip");
    const old = place(4);
    buffer.x = 0;
    buffer.y = 1;
    place(2);
    storage.deleteImage(old.id);
    overwrite(0, 1);
    assert.deepEqual(render(), [{ sx: 0, sy: 0, width: 20, height: 20, x: 0, y: 20 }]);
    assert.deepEqual(placeholders, [[0, 0, 1], [2, 0, 2]], "only still-flagged cells keep placeholder behavior");
  });

  for (const layer of ["top", "bottom"]) {
    test(`${format}: Kitty ${layer} placement survives text overwrites and keeps merged runs`, async t => {
      const { ImageAddon } = await loadAddon();
      const { place, overwrite, render, placeholders } = setup(ImageAddon, t, "kitty", layer);
      const { spec } = place();
      assert.equal(spec.kitty, true, "real Kitty storage marks the shared spec");
      const expected = [{ sx: 0, sy: 0, width: 40, height: 20, x: 0, y: 0 }];
      assert.deepEqual(render(), expected);
      overwrite(0, 1, "x");
      assert.deepEqual(render(), expected, "merge includes the unflagged cell");
      for (let col = 0; col < 4; col++) overwrite(0, col);
      assert.deepEqual(render(), expected, "fallback still finds Kitty without HAS_EXTENDED");
      assert.deepEqual(placeholders, []);
    });
  }
}
