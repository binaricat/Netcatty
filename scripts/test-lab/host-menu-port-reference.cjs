// Run with Node and an installed Electron reference checkout. A display is required.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");

async function buildAndRun() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const { createServer } = await import(load.resolve("vite"));
  const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-menu-port-reference-"));
  try {
    const server = await createServer({
      root: source, configFile: false, plugins: [tailwind()], logLevel: "error",
      server: { middlewareMode: true, hmr: false }, optimizeDeps: { noDiscovery: true },
    });
    try {
      const css = await server.transformRequest("/index.css?direct");
      fs.writeFileSync(path.join(dir, "app.css"), css.code);
    } finally {
      await server.close();
    }
    load("esbuild").buildSync({
      absWorkingDir: source,
      stdin: {
        contents: fs.readFileSync(path.join(__dirname, "fixtures/host-menu-port-reference.jsx"), "utf8"),
        resolveDir: source, loader: "jsx",
      },
      jsx: "automatic", bundle: true, format: "esm", logLevel: "error",
      define: { "process.env.NODE_ENV": '"production"' },
      loader: { ".svg": "dataurl", ".png": "dataurl", ".wasm": "dataurl" },
      outfile: path.join(dir, "bundle.js"),
    });
    fs.writeFileSync(path.join(dir, "index.html"),
      '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="app.css">' +
      '<div id="root"></div><script type="module" src="bundle.js"></script>');
    execFileSync(load("electron"), [__filename, dir, ...process.argv.slice(3)], { stdio: "inherit", timeout: 120000 });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

async function exerciseWindow(web) {
  const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
  const read = expression => web.executeJavaScript(expression);
  const send = (command, params) => web.debugger.sendCommand(command, params);
  const selector = css => "document.querySelector(" + JSON.stringify(css) + ")";
  const byText = (css, text) => "[...document.querySelectorAll(" + JSON.stringify(css) +
    ")].find(el => el.textContent.trim() === " + JSON.stringify(text) + ")";
  async function until(expression) {
    const deadline = Date.now() + 8000;
    while (Date.now() < deadline) {
      if (await read(expression)) return;
      await pause(50);
    }
    throw Error("Timed out waiting for " + expression);
  }
  async function click(expression, button = "left", point) {
    await until("Boolean(" + expression + ")");
    await read("(" + expression + ').scrollIntoView({block:"nearest",behavior:"instant"})');
    await pause(150);
    const position = await read(`(() => {
      const element = ${expression};
      const rect = element.getBoundingClientRect(), x = ${point?.x ?? "rect.x + rect.width/2"}, y = ${point?.y ?? "rect.y + rect.height/2"};
      if (!element.contains(document.elementFromPoint(x,y))) throw Error("Click target is covered");
      return {x,y};
    })()`);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", ...position });
    for (const type of ["mousePressed", "mouseReleased"]) {
      await send("Input.dispatchMouseEvent", { type, ...position, button, clickCount: 1 });
    }
    await pause(100);
    return position;
  }
  async function key(key, code, virtualKey, modifiers = 0) {
    for (const type of ["keyDown", "keyUp"]) {
      await send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: virtualKey, modifiers });
    }
    await pause(50);
  }
  async function replaceField(field, text) {
    await click(field);
    await key("a", "KeyA", 65, process.platform === "darwin" ? 4 : 2);
    await send("Input.insertText", { text });
    await pause(100);
  }
  async function mount(kind, inherited = false) {
    await read("window.mountFixture(" + JSON.stringify(kind) + "," + inherited + ")");
    await pause(200);
  }
  web.debugger.attach("1.3");
  await until("typeof window.mountFixture === 'function'");
  if (process.argv.includes("--picker-tab-order")) {
    const press = async chord => {
      execFileSync("xdotool", ["key", "--clearmodifiers", chord]);
      await pause(90);
    };
    await mount("picker-tab-order");
    await click(selector("input"));
    for (const [icon, label] of [[".lucide-tag", "Work"], [".lucide-arrow-up-narrow-wide", "By IP"]]) {
      await press("Tab");
      assert(await read("Boolean(document.activeElement.querySelector(" + JSON.stringify(icon) + "))"));
      const size = await read("(()=>{ const r=document.activeElement.getBoundingClientRect(); return [r.width,r.height] })()");
      assert.deepEqual(size, [32, 32]);
      await press("Return");
      await until("document.querySelector('div.fixed.bg-popover')?.textContent.includes(" + JSON.stringify(label) + ")");
      await press("Escape");
      await until("!document.querySelector('div.fixed.bg-popover')");
    }
    await press("Tab");
    assert.equal(await read("document.activeElement.getAttribute('role')"), "listbox");
    await press("Return");
    await until("window.results.includes('saved-ssh')");

    await mount("weight-tab-order");
    await click(byText("button", "Font"));
    const combo = selector('[role="combobox"]');
    await click("(" + combo + ").parentElement.parentElement.previousElementSibling.querySelector('button:last-child')");
    await press("Tab");
    assert(await read("document.activeElement === " + combo));
    await press("Return");
    await until("Boolean(document.querySelector('[role=listbox]'))");
    await press("Down");
    await press("Return");
    await until("window.results.includes(500)");
    console.log("Tab reached Tags, Sort, the saved host and font weight. Keyboard selected the host and weight 500.");
    return;
  }
  if (process.argv.includes("--quick-connect-keyboard")) {
    await mount("quick-connect-keyboard");
    const physicalKey = async name => {
      execFileSync("xdotool", ["key", "--clearmodifiers", name]);
      await pause(100);
    };
    const ssh = selector('button[data-protocol="ssh"]');
    const rdp = selector('button[data-protocol="rdp"]');
    const vnc = selector('button[data-protocol="vnc"]');
    const port = selector('button[data-protocol="ssh"] input');
    const panelSelector = JSON.stringify("[class*='w-[560px]']");
    const panelWidth = await read("(" + ssh + ").closest(" + panelSelector + ").getBoundingClientRect().width");
    assert.equal(panelWidth, 560);
    const presets = selector('input[placeholder="Choose a saved identity"]');
    await click(presets);
    await until("(" + presets + ').getAttribute("aria-expanded")==="true"');
    await physicalKey("Escape");
    await until("(" + presets + ').getAttribute("aria-expanded")==="false"');
    await replaceField(port, "5981");
    await physicalKey("Escape");
    assert.equal(await read("("+port+").value"), "5981");
    assert.equal(await read("document.activeElement==="+port), true);
    await physicalKey("Tab");
    assert.equal(await read("document.activeElement==="+rdp), true);
    await physicalKey("Return");
    assert.equal(await read("("+rdp+').getAttribute("aria-pressed")'), "true");
    await physicalKey("Tab");
    await physicalKey("Tab");
    assert.equal(await read("document.activeElement==="+vnc), true);
    await physicalKey("space");
    assert.equal(await read("("+vnc+').getAttribute("aria-pressed")'), "true");
    await click(byText("button", "Continue"));
    const password = selector("#quick-password");
    await until("Boolean("+password+")");
    assert.equal(await read("document.activeElement==="+password), true);
    await physicalKey("Escape");
    await until("Boolean("+password+")");
    const saveChoices = selector('button[aria-label="Continue & Save"]');
    await click(saveChoices);
    const saveItem = byText("button", "Continue & Save");
    await until("Boolean(" + saveItem + ")");
    await physicalKey("Escape");
    await until("!(" + saveItem + ")");
    await click(password);
    await physicalKey("Return");
    await until("window.results.length===1");
    const connected = await read("window.results[0]");
    assert.equal(connected.protocol, "vnc");
    assert.equal(connected.port, 5981);
    console.log("Quick Connect keeps the port and focus through Escape, keyboard protocol changes and passwordless VNC.");
    return;
  }
  const menuItems = 'document.querySelectorAll("[role=menuitem]")';
  const labels = () => read("[..." + menuItems + "].map(e => e.innerText.trim())");
  await mount("tabs");
  const edit = "terminal.layer.hostTree.editHost";
  for (const id of ["temporary", "saved-local", "saved-ssh"]) {
    const tab = selector('[data-tab-id="' + id + '"]');
    if (id === "temporary") {
      for (const y of [8, 16, 22]) {
        await click(tab, "right", { x: 153, y });
        await until(menuItems + ".length > 0");
        assert.equal((await labels()).includes(edit), false);
        // Radix places a context menu to the right of the mouse anchor with a 2px offset.
        const geometry = await read(`(() => {
          const menu = document.querySelector("[role=menu]");
          const bounds = menu.getBoundingClientRect();
          return [menu.dataset.side, bounds.x, bounds.y];
        })()`);
        assert.deepEqual(geometry, ["right", 155, y]);
        await key("Escape", "Escape", 27);
      }
      const width = await read("innerWidth");
      const originalStyle = await read("(" + tab + ").style.cssText");
      await read("void Object.assign((" + tab + ").style, {position:'fixed',top:0,right:0,width:'240px',zIndex:1})");
      for (const margin of [4, 30]) {
        const x = width - margin;
        await click(tab, "right", { x, y: 22 });
        await until(menuItems + ".length > 0");
        const [side, right, top] = await read(`(() => {
          const menu = document.querySelector("[role=menu]");
          const bounds = menu.getBoundingClientRect();
          return [menu.dataset.side, bounds.right, bounds.top];
        })()`);
        assert.equal(side, "left");
        // Chromium rounds the popper translation to a device pixel.
        assert.ok(Math.abs(right - (x - 2)) < 1, JSON.stringify({ x, right }));
        assert.equal(top, 22);
        await key("Escape", "Escape", 27);
      }
      await read("(" + tab + ").style.cssText = " + JSON.stringify(originalStyle));
    } else {
      await click(tab, "right");
      await click(byText("[role=menuitem]", edit));
      assert.equal(await read("window.results.at(-1)"), id);
    }
    console.log("Session menu passed:", id);
  }
  await mount("binding-menus");
  const tab = id => selector('[data-tab-id="' + id + '"]');
  async function hints(id, close, add) {
    await click(tab(id), "right");
    await until(menuItems + ".length > 0");
    const values = await read(`[...${menuItems}].map(row => {
      const hint = row.querySelector("span.ml-auto");
      return [row.textContent.slice(0, hint ? -hint.textContent.length : undefined).trim(), hint?.textContent ?? null];
    })`);
    assert.deepEqual(values.find(([name]) => name === "Close"), ["Close", close], id);
    if (id === "workspace") {
      assert.deepEqual(values.find(([name]) => name === "Add Session to Workspace"), ["Add Session to Workspace", add]);
    }
    await key("Escape", "Escape", 27);
  }
  const custom = {
    "add-session-to-workspace":{pc:"Shift + Ctrl + Y",mac:"⌘ + Ctrl + Alt + Y"},
    "close-tab":{pc:"Disabled",mac:"Disabled",extra:[{pc:"Ctrl + F4",mac:"⌘ + ⌥ + Z"},{pc:"F9",mac:"F10"}]},
  };
  for (const [scheme, bindings, add, close] of [
    ["pc", {}, "Ctrl+N", "Ctrl+W"], ["mac", {}, "⌘N", "⌘W"],
    ["pc", custom, "Shift+Ctrl+Y", "Ctrl+F4"], ["mac", custom, "⌃⌥⌘Y", "⌥⌘Z"],
    ["disabled", custom, null, null],
    ["pc", {"add-session-to-workspace":{pc:"Disabled"},copy:{pc:"Ctrl + W"}}, null, null],
  ]) {
    await read("window.setMenuBindings(" + JSON.stringify(scheme) + "," + JSON.stringify(bindings) + ")");
    await click(tab("workspace"));
    await hints("workspace", close, add);
    await hints("editor", null);
    await hints("session", null);
    await click(tab("session"));
    await hints("session", close);
    await hints("workspace", null, null);
    await click(tab("editor"));
    await hints("editor", close);
  }
  await read('window.setMenuBindings("pc",{})');
  await mount("binding-menus", true);
  await until(tab("editor") + '.dataset.state === "active"');
  await hints("editor", null);
  console.log("Top tab binding hints passed active, inactive and detached menus in all six settings configurations.");
  for (const surface of ["scripts", "scripts-bottom"]) {
    await mount(surface);
    for (const [label, body] of [["Window command", "echo window-command"], ["Window script", "await terminal.sendLine(42)"]]) {
      const row = "(" + byText("button span", label) + ").closest('button')";
      for (const side of ["right", "left"]) {
        const pointer = await click(row, "right", {
          x: side === "right" ? "Math.round(rect.left + 8)" : "Math.round(rect.right - 8)",
          y: "Math.round(rect.y + rect.height / 2)",
        });
        const copy = byText("[role=menuitem]", "Copy command");
        await until("Boolean(" + copy + ")");
        const menu = await read(`(() => {
          const el = document.querySelector("[role=menu]"), rect = el.getBoundingClientRect();
          return {side: el.dataset.side, left: rect.left, right: rect.right, top: rect.top,
            height: rect.height, viewportHeight: innerHeight};
        })()`);
        assert.equal(menu.side, side);
        assert.equal(Math.round(side === "right" ? menu.left : menu.right), pointer.x + (side === "right" ? 2 : -2));
        assert.equal(menu.top, Math.min(pointer.y, menu.viewportHeight - 12 - menu.height));
        await click(copy);
        assert.equal(await require("electron").clipboard.readText(), body);
      }
      console.log("Script library menu passed:", surface, label);
    }
  }
  for (const [id, action] of [["saved-ssh", "edit"], ["saved-local", "connect"]]) {
    await mount("switcher");
    const hostRow = "(" + byText("span", id) + ").closest('.cursor-pointer')";
    await click(hostRow, "right", {x: "rect.right-12",y: "rect.y + rect.height/2"});
    await until(menuItems + ".length === 2");
    const selected = id === "saved-local";
    assert.deepEqual(await labels(), [selected ? "Connect\nEnter" : "Connect", "Edit host"]);
    const command = menuItems + (action === "edit" ? "[1]" : "[0]");
    assert(await read(`(() => {
      const item = ${command}.getBoundingClientRect();
      return item.x + item.width / 2 > document.querySelector('[data-host-picker-virtual="quick-switcher"]').parentNode.getBoundingClientRect().right;
    })()`));
    await click(command);
    assert.equal(await read("window.results.at(-1)"), action + " " + id);
    console.log("Switcher menu passed:", id, action, selected ? "with Enter" : "without Enter");
  }
  await mount("switcher");
  await until('document.activeElement.tagName === "INPUT"');
  await key("Enter", "Enter", 13);
  assert.deepEqual(await read("window.results"), ["connect saved-local"]);
  console.log("A single Enter connected the selected host once.");
  for (const kind of ["group", "standalone", "companion"]) {
    for (const inherited of [false, true]) {
      await mount(kind, inherited);
      if (kind !== "standalone") await click(byText("button", "VNC"));
      const port = selector('input[placeholder="' + (inherited ? "5914" : "5900 or :0") + '"]');
      const value = "(" + port + ").value";
      assert.equal(await read(value), "5907");
      await replaceField(port, ":2");
      await key("Tab", "Tab", 9);
      await key("Escape", "Escape", 27); // Dismiss the next control's keyboard tooltip.
      assert.equal(await read(value), "5902");
      await replaceField(port, "x");
      assert.equal(await read(value), "x");
      await click(selector('button[aria-label="Save"]'));
      await until("window.results.length > 0");
      const saved = await read("window.results.at(-1)");
      const expected = kind === "group" ? 5902 : inherited ? undefined : 5900;
      assert.equal(await read(value), expected === undefined ? "" : String(expected));
      assert.equal(saved.vncConfig?.port, expected);
      if (kind === "standalone") assert.equal(saved.port, expected);
      console.log("VNC Save passed:", kind, inherited ? "parent 5914" : "no parent", expected ?? "inherited");
    }
  }
  for (const protocol of ["ssh", "rdp", "vnc", "mosh", "et", "telnet"]) {
    await mount("quick-connect");
    const card = 'button[data-protocol="' + protocol + '"]';
    const port = selector(card + " input");
    await replaceField(selector('button[data-protocol="ssh"] input'), "80");
    if (protocol !== "ssh") await click(selector(card + " svg"));
    assert.equal(await read("(" + port + ").value"), "80");
    await click(byText("button", "Continue"));
    await click(byText("button", "Back"));
    await replaceField(port, "71");
    const expected = protocol === "vnc" ? 5971 : 71;
    assert.equal(await read("(" + port + ").value"), String(expected));
    await click(byText("button", "Continue"));
    if (protocol !== "vnc") {
      await click(byText("button", "Continue"));
      await replaceField(selector("#quick-password"), "wizard-test");
    }
    await click(byText("button", "Continue"));
    await until("window.results.length > 0");
    assert.equal(await read("window.results.at(-1).port"), expected);
    console.log("Quick Connect port passed:", protocol, expected);
  }

}

if (process.versions.electron) {
  const { app, BrowserWindow } = require("electron");
  const dir = process.argv[2];
  app.setPath("userData", path.join(dir, "profile"));
  app.commandLine.appendSwitch("disable-background-networking");
  app.whenReady().then(async () => {
    const win = new BrowserWindow({ width: 1080, height: 900, show: true, webPreferences: { sandbox: true } });
    await win.loadFile(path.join(dir, "index.html"));
    win.focus();
    await exerciseWindow(win.webContents);
    app.exit(0);
  }).catch(error => { console.error(error); app.exit(1); });
} else {
  buildAndRun().catch(error => { console.error(error); process.exitCode = 1; });
}
