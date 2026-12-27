// Use an isolated graphical session. The paste case writes to its clipboard.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");

async function run() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-local-command-"));
  try {
    const { createServer } = await import(load.resolve("vite"));
    const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
    const server = await createServer({ root: source, configFile: false, plugins: [tailwind()], logLevel: "error",
      server: { middlewareMode: true }, optimizeDeps: { noDiscovery: true } });
    try {
      const css = await server.transformRequest("/index.css?direct");
      fs.writeFileSync(path.join(dir, "app.css"), css.code);
    } finally {
      await server.close();
    }
    load("esbuild").buildSync({
      absWorkingDir: source,
      stdin: {
        contents: fs.readFileSync(path.join(__dirname, "fixtures/local-shell-command-reference.jsx"), "utf8"),
        resolveDir: source,
        loader: "jsx",
      },
      jsx: "automatic", bundle: true, format: "esm", logLevel: "error",
      define: { "process.env.NODE_ENV": '"production"' },
      loader: { ".svg": "dataurl", ".png": "dataurl", ".wasm": "dataurl" },
      outfile: path.join(dir, "bundle.js"),
    });
    fs.writeFileSync(path.join(dir, "index.html"), '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="app.css"><div id="root"></div><script type="module" src="bundle.js"></script>');
    execFileSync(load("electron"), [__filename, dir], { stdio: "inherit", timeout: 120000 });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

async function exercise(app, BrowserWindow, clipboard) {
  const dir = process.argv[2];
  app.setPath("userData", path.join(dir, "isolated-profile"));
  await app.whenReady();
  const window = new BrowserWindow({ width: 1280, height: 800, useContentSize: true, autoHideMenuBar: true, show: true, webPreferences: { sandbox: true } });
  const web = window.webContents;
  await window.loadFile(path.join(dir, "index.html"));
  window.focus();
  web.debugger.attach("1.3");
  const send = (name, args) => web.debugger.sendCommand(name, args);
  const read = expr => web.executeJavaScript(expr);
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  async function until(expr) {
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      if (await read(expr)) return;
      await wait(50);
    }
    throw Error("Timed out waiting for " + expr);
  }
  const textarea = 'document.getElementById("local-shell-startup-command")';
  const save = '[...document.querySelectorAll("button")].find(e => e.textContent.trim() === "Save")';
  async function click(expr) {
    await until("Boolean(" + expr + ")");
    const position = await read(`(() => {
      const element = ${expr};
      element.scrollIntoView({block: "nearest"});
      const b = element.getBoundingClientRect(), x = b.x + b.width/2, y = b.y + b.height/2;
      if (!element.contains(document.elementFromPoint(x,y))) throw Error("Control is covered");
      return {x,y};
    })()`);
    for (const type of ["mousePressed", "mouseReleased"]) {
      await send("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...position });
    }
  }
  async function key(key, code, windowsVirtualKeyCode, modifiers = 0) {
    for (const type of ["keyDown", "keyUp"]) {
      await send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode, modifiers,
        ...(type === "keyDown" && key === "Enter" ? { text: "\r" } : {}) });
    }
  }
  const selectAll = () => key("a", "KeyA", 65, process.platform === "darwin" ? 4 : 2);
  let hostId;
  async function saveAndReopen(raw, expected = raw) {
    await until(textarea + ".value === " + JSON.stringify(raw));
    await click(save);
    await until("window.savedCommand?.id && window.savedCommand.value === " + JSON.stringify(expected));
    const stored = await read("window.savedCommand");
    hostId ??= stored.id;
    assert.equal(stored.id, hostId);
    web.reload();
    await until("document.readyState === 'complete' && Boolean(" + textarea + ") && !window.savedCommand");
    assert.equal(await read(textarea + ".value"), expected ?? "");
  }
  await click(textarea);
  await send("Input.insertText", { text: "  echo first" });
  await key("Enter", "Enter", 13);
  await send("Input.insertText", { text: "echo second  " });
  await saveAndReopen("  echo first\necho second  ");
  console.log("Enter, surrounding spaces, vault persistence and reopening passed");

  await click(textarea);
  await selectAll();
  const pasted = "  echo first\n\techo second\n";
  clipboard.writeText(pasted);
  web.paste();
  await saveAndReopen(pasted);
  console.log("Pasted newline, indentation and final newline survived a vault reload");

  await click(textarea);
  await selectAll();
  await send("Input.insertText", { text: "  \n\t " });
  await saveAndReopen("  \n\t ", null);
  console.log("Whitespace-only input cleared the saved startup command");

  const start = 'document.getElementById("local-shell-start-dir")';
  const label = 'document.querySelector("label[for=local-shell-start-dir]")';
  const reset = 'document.querySelector("button[aria-label=Reset]")';
  for (const surface of ["vault", "work"]) {
    await window.loadFile(path.join(dir, "index.html"), { query: { surface }, hash: surface });
    await until("Boolean(" + start + ")");
    await read('Promise.all([document.fonts.ready, ...document.querySelector("[data-section=local-shell-host-details-panel]").getAnimations().map(a => a.finished)])');
    await click(label);
    await until("document.activeElement === " + start);
    assert.equal(await read(reset), null);
    await send("Input.insertText", { text: "  /tmp/Project A  " });
    await until("Boolean(" + reset + ")");
    const geometry = await read(`(() => {
      const field = ${start}, button = ${reset}, title = ${label};
      const rect = node => {const r = node.getBoundingClientRect(); return [r.x,r.y,r.width,r.height];};
      const style = getComputedStyle(field);
      return {label:rect(title), field:rect(field), reset:rect(button), font:style.fontFamily, size:style.fontSize,
        rightPadding:style.paddingRight};
    })()`);
    assert.equal(geometry.field[3], 40);
    assert.deepEqual(geometry.reset.slice(2), [22,22]);
    assert.equal(geometry.field[0] + geometry.field[2] - geometry.reset[0] - geometry.reset[2], 8);
    console.log(surface, "Start directory geometry", geometry);
    await click(save);
    await until("window.savedCommand?.startDir === '/tmp/Project A'");
    const toastText = "Host updated. Connection settings will apply the next time you connect.";
    const notice = '[...document.querySelectorAll("div")].find(e => !e.children.length && e.textContent.trim() === '
      + JSON.stringify(toastText) + ')?.parentElement.parentElement';
    if (surface === "work") await until("Boolean(" + notice + ")");
    else assert.equal(await read("Boolean(" + notice + ")"), false);
    await click('document.getElementById("reopen")');
    await until("Boolean(" + start + ") && " + start + ".value === '/tmp/Project A'");
    if (surface === "work") {
      await read('Promise.all((' + notice + ').getAnimations().map(a => a.finished))');
      const hit = await read(`(() => {
        const save = ${save}, toast = ${notice};
        const rect = node => {const r = node.getBoundingClientRect(); return [r.x,r.y,r.width,r.height];};
        const [x,y,w,h] = rect(save);
        return {save:rect(save), toast:rect(toast), covered:toast.contains(document.elementFromPoint(x+w/2,y+h/2))};
      })()`);
      assert.equal(hit.covered, true);
      console.log("Work-surface previous save notification covers Save:", hit);
      await until("!(" + notice + ")");
    }
    if (surface === "work") {
      await click(label);
      await key("Tab", "Tab", 9);
      await until("document.activeElement === " + reset);
      await key(" ", "Space", 32);
    } else {
      await click(reset);
    }
    await until(start + ".value === '' && !(" + reset + ")");
    await click(save);
    await until("window.savedCommand && !window.savedCommand.hasStartDir");
    web.reload();
    await until("Boolean(" + start + ") && !window.savedCommand && " + start + ".value === ''");
    assert.equal(await read(reset), null);
  }
  console.log("Vault and work-surface Start directory labels focus the field; Reset, trim and reload passed.");
}

if (process.versions.electron) {
  const { app, BrowserWindow, clipboard } = require("electron");
  exercise(app, BrowserWindow, clipboard).then(() => app.exit(0)).catch(error => { console.error(error); app.exit(1); });
} else {
  run();
}
