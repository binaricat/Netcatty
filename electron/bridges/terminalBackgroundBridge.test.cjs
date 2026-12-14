const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const {
  _isSafeFileNameForTests,
  _parseDataUrlForTests,
  _setDepsForTests,
  _saveImageForTests,
  _loadImageForTests,
  _clearImageForTests,
} = require("./terminalBackgroundBridge.cjs");

const ONE_PIXEL_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3Q6wAAAABJRU5ErkJggg==";
const TINY_JPEG =
  `data:image/jpeg;base64,${Buffer.from([0xff, 0xd8, 0xff, 0xe0]).toString("base64")}`;
const TINY_WEBP =
  `data:image/webp;base64,${Buffer.from("RIFF0000WEBP", "ascii").toString("base64")}`;

test("terminal background filenames stay inside the background directory", () => {
  assert.equal(_isSafeFileNameForTests("background-1.png"), true);
  assert.equal(_isSafeFileNameForTests("../background-1.png"), false);
  assert.equal(_isSafeFileNameForTests("folder/background-1.png"), false);
  assert.equal(_isSafeFileNameForTests("background-1.svg"), false);
  assert.equal(_isSafeFileNameForTests(""), false);
});

test("terminal background data URLs accept supported image signatures", () => {
  const parsed = _parseDataUrlForTests(ONE_PIXEL_PNG);
  assert.equal(parsed.extension, "png");
  assert.ok(parsed.bytes.length > 0);
  assert.equal(_parseDataUrlForTests(TINY_JPEG).extension, "jpg");
  assert.equal(_parseDataUrlForTests(TINY_WEBP).extension, "webp");
});

test("terminal background data URLs reject scripts and malformed payloads", () => {
  assert.throws(
    () => _parseDataUrlForTests("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="),
    /unsupported_format/,
  );
  assert.throws(
    () => _parseDataUrlForTests("not-a-data-url"),
    /unsupported_format/,
  );
  assert.throws(
    () => _parseDataUrlForTests("data:image/png;base64,"),
    /unsupported_format/,
  );
  assert.throws(
    () => _parseDataUrlForTests("data:image/png;base64,bm90LWFuLWltYWdl"),
    /unsupported_format/,
  );
  assert.throws(
    () => _parseDataUrlForTests(ONE_PIXEL_PNG.replace("data:image/png", "data:image/jpeg")),
    /unsupported_format/,
  );
});

test("terminal background files can be saved, reloaded, replaced, and removed", async (t) => {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "netcatty-terminal-background-"));
  t.after(async () => {
    fs.rmSync(root, { recursive: true, force: true });
  });
  const managedTempDir = path.join(root, "managed-temp");
  await fs.promises.mkdir(managedTempDir, { recursive: true });
  _setDepsForTests({
    userDataDir: root,
    tempDirBridge: { getTempFilePath: (name) => path.join(managedTempDir, name) },
  });

  const first = await _saveImageForTests({
    dataUrl: ONE_PIXEL_PNG,
    previousFileName: null,
  });
  assert.match(first.fileName, /^background-\d+-[a-f0-9]+\.png$/);

  const loaded = await _loadImageForTests({ fileName: first.fileName });
  assert.equal(loaded.status, "ready");
  assert.equal(loaded.dataUrl, ONE_PIXEL_PNG);

  const second = await _saveImageForTests({
    dataUrl: ONE_PIXEL_PNG,
    previousFileName: first.fileName,
  });
  assert.notEqual(second.fileName, first.fileName);
  assert.equal(
    await fs.promises.stat(path.join(root, "terminal-backgrounds", first.fileName))
      .then(() => true, () => false),
    false,
  );

  const cleared = await _clearImageForTests({ fileName: second.fileName });
  assert.equal(cleared.success, true);
  assert.deepEqual(await _loadImageForTests({ fileName: second.fileName }), { status: "missing" });
  assert.deepEqual(await fs.promises.readdir(managedTempDir), []);
  assert.deepEqual(
    (await fs.promises.readdir(path.join(root, "terminal-backgrounds")))
      .filter((name) => name.endsWith(".tmp")),
    [],
  );
});

async function createBridgeFixture(t) {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "netcatty-terminal-background-"));
  t.after(async () => {
    fs.rmSync(root, { recursive: true, force: true });
  });
  const managedTempDir = path.join(root, "managed-temp");
  await fs.promises.mkdir(managedTempDir, { recursive: true });
  _setDepsForTests({
    userDataDir: root,
    tempDirBridge: { getTempFilePath: (name) => path.join(managedTempDir, name) },
  });
  return {
    root,
    managedTempDir,
    backgroundDir: path.join(root, "terminal-backgrounds"),
  };
}

test("terminal background save cleans up the managed staging file when publishing fails", async (t) => {
  const fixture = await createBridgeFixture(t);
  const first = await _saveImageForTests({ dataUrl: ONE_PIXEL_PNG, previousFileName: null });
  const originalRename = fs.promises.rename;
  fs.promises.rename = async () => {
    const error = new Error("simulated rename failure");
    error.code = "EACCES";
    throw error;
  };
  t.after(() => {
    fs.promises.rename = originalRename;
  });

  await assert.rejects(
    () => _saveImageForTests({ dataUrl: ONE_PIXEL_PNG, previousFileName: first.fileName }),
    /simulated rename failure/,
  );
  assert.deepEqual(await fs.promises.readdir(fixture.managedTempDir), []);
  assert.deepEqual(
    await fs.promises.readdir(fixture.backgroundDir),
    [first.fileName],
  );
});

test("terminal background save falls back to copying across volumes", async (t) => {
  const fixture = await createBridgeFixture(t);
  const originalRename = fs.promises.rename;
  fs.promises.rename = async () => {
    const error = new Error("cross-device link not permitted");
    error.code = "EXDEV";
    throw error;
  };
  t.after(() => {
    fs.promises.rename = originalRename;
  });

  const saved = await _saveImageForTests({ dataUrl: ONE_PIXEL_PNG, previousFileName: null });
  const loaded = await _loadImageForTests({ fileName: saved.fileName });
  assert.equal(loaded.status, "ready");
  assert.equal(loaded.dataUrl, ONE_PIXEL_PNG);
  assert.deepEqual(await fs.promises.readdir(fixture.managedTempDir), []);
  assert.deepEqual(await fs.promises.readdir(fixture.backgroundDir), [saved.fileName]);
});
