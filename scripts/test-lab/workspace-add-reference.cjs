// Node entry point. Pass the Electron reference checkout and run with a graphical display.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");

async function run() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-workspace-add-"));
  try {
    // Mount AppView's own onAdd wiring so a target-routing regression also fails this check.
    const ts = load("typescript");
    const appView = ts.createSourceFile("AppView.tsx", fs.readFileSync(path.join(source, "application/app/AppView.tsx"), "utf8"),
      ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const dialogs = [], createHandlers = [];
    function visit(node) {
      if (ts.isJsxSelfClosingElement(node) && node.tagName.getText() === "AddToWorkspaceDialog") dialogs.push(node.getText());
      if (ts.isJsxSelfClosingElement(node) && node.tagName.getText() === "QuickSwitcherOverlay") {
        const handler = node.attributes.properties.find(attr => attr.name?.getText() === "onCreateWorkspace");
        createHandlers.push(handler.initializer.expression.getText());
      }
      ts.forEachChild(node, visit);
    }
    visit(appView);
    assert.equal(dialogs.length, 1);
    assert(appView.text.indexOf("<QuickSwitcherOverlay") > appView.text.indexOf("<AddToWorkspaceDialog"));
    assert.equal(createHandlers.length, 1);
    const fixture = fs.readFileSync(path.join(__dirname, "fixtures/workspace-add-reference.jsx"), "utf8")
      .replace("/* APPVIEW_WORKSPACE_DIALOG */", () => dialogs[0])
      .replace("/* APPVIEW_CREATE_HANDLER */", () => createHandlers[0]);
    const { createServer } = await import(load.resolve("vite"));
    const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
    const server = await createServer({ root: source, configFile: false, plugins: [tailwind()],
      logLevel: "error", server: { middlewareMode: true }, optimizeDeps: { noDiscovery: true } });
    try {
      fs.writeFileSync(path.join(dir, "app.css"), (await server.transformRequest("/index.css?direct")).code);
    } finally { await server.close(); }
    load("esbuild").buildSync({
      absWorkingDir: source, stdin: { contents: fixture, resolveDir: source, loader: "jsx" },
      jsx: "automatic", bundle: true, format: "esm", logLevel: "error",
      define: { "process.env.NODE_ENV": '"production"', __REFERENCE_DIR__: JSON.stringify(dir) },
      loader: { ".svg": "dataurl", ".png": "dataurl", ".wasm": "dataurl", ".woff": "file", ".woff2": "file" },
      outfile: path.join(dir, "bundle.js"),
    });
    fs.writeFileSync(path.join(dir, "index.html"),
      '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="bundle.css"><link rel="stylesheet" href="app.css"><div id="root"></div><script type="module" src="bundle.js"></script>');
    fs.writeFileSync(path.join(dir, "preload.cjs"), `
      const { contextBridge, ipcRenderer } = require("electron");
      contextBridge.exposeInMainWorld("referencePty", {
        start: async options => (await ipcRenderer.invoke("reference:local-start", options)).sessionId,
        write: (id, data) => ipcRenderer.send("reference:local-write", id, data),
      });
    `);
    const env = { ...process.env, TMPDIR: dir };
    if (process.platform === "linux") env.SHELL = "/bin/sh";
    execFileSync(load("electron"), [__filename, dir, source, ...process.argv.slice(3)], { env, stdio: "inherit", timeout: 90000 });
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}

async function exercise() {
  const { app, BrowserWindow, ipcMain } = require("electron");
  const dir = process.argv[2];
  app.setPath("userData", path.join(dir, "profile"));
  await app.whenReady();
  const win = new BrowserWindow({ width: 1080, height: 800, show: true,
    webPreferences: { sandbox: true, preload: path.join(dir, "preload.cjs") } });
  const web = win.webContents;
  const sessions = new Map(), starts = new Map();
  let bridge;
  if (process.platform === "linux") {
    bridge = require(path.join(process.argv[3], "electron/bridges/terminalBridge.cjs"));
    bridge.init({ sessions, electronModule: require("electron") });
    ipcMain.handle("reference:local-start", async (event, options) => {
      assert.equal(event.sender, web);
      starts.set(options.sessionId, options);
      return bridge.startLocalSession(event, options);
    });
    ipcMain.on("reference:local-write", (event, id, data) => {
      assert.equal(event.sender, web);
      bridge.writeToSession(event, { sessionId: id, data });
    });
    app.on("before-quit", () => bridge.cleanupAllSessions());
  }
  const read = expression => web.executeJavaScript(expression);
  const send = (name, args) => web.debugger.sendCommand(name, args);
  web.debugger.attach("1.3");
  await win.loadFile(path.join(dir, "index.html"));
  win.focus();
  async function until(expr) {
    const end = Date.now() + 7000;
    do {
      if (await read(expr)) return;
      await new Promise(resolve => setTimeout(resolve, 40));
    } while (Date.now() < end);
    throw Error("Timed out waiting for " + expr);
  }
  async function click(expr, button = "left") {
    await until('Boolean(' + expr + ')');
    const point = await read(`(() => {
      const el = ${expr}, b = el.getBoundingClientRect(), x = b.x + b.width/2, y = b.y + b.height/2;
      if (!el.contains(document.elementFromPoint(x,y))) throw Error("Click target covered: " + el.textContent);
      return {x,y};
    })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
      await send("Input.dispatchMouseEvent", { type, button, clickCount: 1, ...point });
    }
  }
  async function key(key, code, windowsVirtualKeyCode, modifiers = 0) {
    for (const type of ["keyDown", "keyUp"]) {
      await send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode, modifiers,
        ...(type === "keyDown" && key === " " ? { text: " " } : {}) });
    }
  }
  const byText = (css, label) => `[...document.querySelectorAll(${JSON.stringify(css)})].find(el => el.textContent.trim() === ${JSON.stringify(label)})`;
  const input = 'document.querySelector("input[placeholder=\'Search hosts, tags, or local shells...\']")';
  const row = label => byText("[data-host-picker-virtual] span", label);
  await until("window.state?.workspaces.length === 2 && window.state.sessions.length === 2");
  const before = await read("window.state");
  const [target, other] = before.workspaces;
  assert.equal(before.active, other.id);
  const inactiveTab = `document.querySelector('[data-tab-id="${target.id}"][data-state="inactive"]')`;
  async function open() {
    await click(inactiveTab, "right");
    await click(byText('[role="menuitem"]', "Add Session to Workspace"));
    await until(`document.activeElement === ${input} && Boolean(${input})`);
    assert.equal(await read(`${input}.parentNode.parentNode.textContent.includes("Target")`), true);
    assert.equal(await read("window.state.active"), other.id);
  }
  async function query(value) {
    await key("a", "KeyA", 65, process.platform === "darwin" ? 4 : 2);
    await send("Input.insertText", { text: value });
    await until(`${input}.value === ${JSON.stringify(value)}`);
  }
  await open();
  const bounds = await read(`(() => { const r = ${input}.parentNode.parentNode.getBoundingClientRect(); return [r.x, r.y, r.width] })()`);
  assert.deepEqual(bounds, [(await read("innerWidth") - 672) / 2, 56, 672]);
  await key("ArrowUp", "ArrowUp", 38);
  await key(" ", "Space", 32);
  await until(`Boolean(${byText("button", "Add 1")}) && ${input}.value === ""`);
  assert(await read(`Boolean((${row("Local Terminal")}).parentNode.querySelector(".lucide-check"))`));
  await key(" ", "Space", 32);
  await until(`Boolean(${byText("button", "Add")}?.disabled)`);
  for (let i = 0; i < 32; i++) await key("ArrowDown", "ArrowDown", 40);
  const last = row("测试终端");
  await until(`Boolean(${last}) && (() => {
    const row = (${last}).getBoundingClientRect(), viewport = document.querySelector("[data-host-picker-virtual]").getBoundingClientRect();
    return row.top >= viewport.top && row.bottom <= viewport.bottom;
  })()`);
  await key("Enter", "Enter", 13);
  await until(`Boolean((${last}).closest(".cursor-pointer").querySelector(".lucide-check"))`);
  for (const text of ["last-tag", "test-account", "Workgroup", "ceshizhongduan", "cszd"]) {
    await query(text);
    await until(`Boolean(${last}) && !${row("Local Terminal")} && !${row("Zulu")}`);
  }
  await key(" ", "Space", 32);
  await until(`${input}.value === "cszd " && Boolean(${byText("button", "Add 1")})`);
  await key("Escape", "Escape", 27);
  await until(`!${input}`);
  assert.deepEqual(await read("window.state"), before);
  console.log("Panel geometry, clamped arrows, reachable last row, Space and tag/user/group/pinyin search passed.");
  await open();
  await click(row("Alpha"));
  await click(byText("button", "Cancel"));
  await until(`!${input}`);
  assert.deepEqual(await read("window.state"), before);
  await open();
  await until(`Boolean(${byText("button", "Add")}?.disabled)`);
  await click(row("Alpha"));
  await click(row("Zulu"));
  await until(`document.activeElement === ${input}`);
  await until(`Boolean(${byText("button", "Add 2")})`);
  await send("Input.insertText", { text: "local terminal" });
  await until(`!${row("Alpha")} && !${row("Zulu")} && Boolean(${row("Local Terminal")})`);
  assert.equal(await read(`Boolean(${byText("button", "Add 2")})`), true);
  await key("Enter", "Enter", 13);
  await until(`Boolean(${byText("button", "Add 3")})`);
  assert.deepEqual(await read("window.state"), before);
  await key("Enter", "Enter", 13, process.platform === "darwin" ? 4 : 2);
  await until(`!${input} && window.state.sessions.length === 5`);
  const after = await read("window.state");
  assert.equal(after.workspaces.length, 2);
  assert.equal(after.active, target.id);
  assert.deepEqual(after.workspaces[1], other);
  const panes = after.workspaces[0].panes;
  assert.deepEqual(panes[0], target.panes[0]);
  assert.deepEqual(panes.slice(1).map(pane => pane.hostId), ["local-terminal", "zulu", "alpha"]);
  assert(panes.every(pane => pane.workspaceId === target.id));
  assert.equal(new Set(after.sessions).size, 5);
  console.log("Inactive workspace stayed inactive on open and Cancel. Selection reset on reopen.");
  console.log("Two reverse clicks, filter, Enter and Ctrl/Cmd+Enter appended temporary local, Zulu, Alpha to the requested workspace in Vault order.");

  async function checkLaunch(pane, launchKind) {
    if (!bridge) return;
    const id = pane.id, marker = path.join(dir, "startup-marker");
    const previous = fs.existsSync(marker) ? fs.readFileSync(marker, "utf8") : "";
    await read("window.startReferencePty(" + JSON.stringify(id) + ")");
    const options = starts.get(id);
    const inheritsShell = launchKind === "append-saved";
    const home = launchKind === "create-saved";
    const shell = inheritsShell ? "/bin/bash" : bridge.getDefaultLocalShell();
    assert.equal(options.shell, inheritsShell ? "/bin/bash" : undefined);
    assert.deepEqual(options.shellArgs, inheritsShell ? ["--noprofile", "--norc"] : undefined);
    assert.equal(options.cwd, home ? "~" : dir);
    const proc = sessions.get(id).proc;
    const executable = fs.realpathSync(shell), cwd = fs.realpathSync(home ? os.homedir() : dir);
    const isExpectedProcess = () => fs.realpathSync("/proc/" + proc.pid + "/exe") === executable
      && fs.realpathSync("/proc/" + proc.pid + "/cwd") === cwd;
    const execDeadline = Date.now() + 5000;
    while (!isExpectedProcess() && Date.now() < execDeadline) await new Promise(resolve => setTimeout(resolve, 20));
    assert(isExpectedProcess(), "spawned PID did not exec " + executable + " in " + cwd);
    const quote = value => "'" + value.replaceAll("'", "'\\''") + "'";
    const sentinel = path.join(dir, id + "-tty");
    // Send through the same PTY after the renderer has scheduled its startup write.
    await new Promise(resolve => setTimeout(resolve, 100));
    bridge.writeToSession({sender: web}, {sessionId: id, data: "tty > " + quote(sentinel) + "\r"});
    const deadline = Date.now() + 5000;
    while ((!fs.existsSync(sentinel) || !fs.statSync(sentinel).size) && Date.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 30));
    }
    assert.match(fs.readFileSync(sentinel, "utf8"), /^\/dev\/pts\//);
    assert.equal(fs.existsSync(marker) ? fs.readFileSync(marker, "utf8") : "", previous + (inheritsShell ? "x" : ""));
    bridge.closeSession({sender: web}, {sessionId: id});
    console.log("Live Electron PTY", launchKind, "spawned", shell, "in", options.cwd,
      "and", inheritsShell ? "executed" : "omitted", "the saved startup command.");
  }
  await checkLaunch(panes[1], "append-temporary");
  await checkLaunch(panes[2], "append-saved");
  const quickSearchExpr = `document.querySelector('input[placeholder="Search hosts or tabs"]')`;
  const newWorkspaceButton = byText("button", "New Workspace");
  // AppView stacks QuickSwitcher after AddToWorkspaceDialog. Exercise the real app key handler.
  const stackedState = () => read(`(() => {
    const add = ${input}, quick = ${quickSearchExpr};
    return {add:add?.value ?? null,quick:quick?.value ?? null,focus:document.activeElement === quick ? "quick" :
      document.activeElement === add ? "add" : document.activeElement.tagName};
  })()`);
  for (const clickOverlappingInput of [false,true]) {
    await key("J","KeyJ",74,10); // Ctrl+Shift+J
    await until(`Boolean(${input}) && document.activeElement === ${input}`);
    await send("Input.insertText",{text:"retain"});
    await key("j","KeyJ",74,2);
    await until(`Boolean(${quickSearchExpr}) && document.activeElement === ${quickSearchExpr}`);
    assert.deepEqual(await stackedState(),{add:"retain",quick:"",focus:"quick"});
    if (clickOverlappingInput) {
      await click(quickSearchExpr);
      await send("Input.insertText",{text:"overlap"});
      await until(`(${quickSearchExpr}).value === "overlap"`);
      assert.deepEqual(await stackedState(),{add:null,quick:"overlap",focus:"quick"});
    }
    await key("Escape","Escape",27);
    await until(`!${quickSearchExpr}`);
    assert.deepEqual(await stackedState(),{add:clickOverlappingInput ? null : "retain",quick:null,focus:"BODY"});
    if (await read(`Boolean(${input})`)) {
      await click(input); await key("Escape","Escape",27); await until(`!${input}`);
    }
  }

  console.log("Stacked pickers: Escape preserved the untouched background draft; a pointer press in the front input dismissed it.");
  for (const mode of ["create","append"]) {
    if (mode === "create") {
      await key("J","KeyJ",74,10);
    } else {
      await click(`document.querySelector('[data-tab-id="${other.id}"]')`,"right");
      await click(byText('[role="menuitem"]',"Add Session to Workspace"));
    }
    await until(`Boolean(${input}) && document.activeElement === ${input}`);
    const title = `(${input}).parentNode.lastElementChild.textContent`;
    assert.equal(await read(title), mode === "create" ? "New Workspace" : "Other");
    await click(row("Zulu"));
    await send("Input.insertText",{text:"retain"});
    await until(`(${input}).value === "retain" && Boolean(${byText("button","Add 1")})`);
    await read(`void (window.previousAddSearch = ${input})`);
    await key("j","KeyJ",74,2);
    await until(`Boolean(${quickSearchExpr}) && document.activeElement === ${quickSearchExpr}`);
    await click(newWorkspaceButton);
    await until(`!${quickSearchExpr} && Boolean(${input})`);
    await until(`document.activeElement === ${input}`);
    const result = {mode,title:await read(title),sameInput:await read(`window.previousAddSearch === ${input}`),
      state:await stackedState(),checked:await read(`Boolean(${byText("button","Add 1")})`),
      addDisabled:await read(`Boolean((${byText("button","Add")})?.disabled)`)};
    assert.deepEqual(result,{mode,title:"New Workspace",sameInput:false,state:{add:"",quick:null,focus:"add"},
      checked:false,addDisabled:true});
    console.log("Stacked New Workspace replaced the " + mode + " draft and focused a fresh, empty create picker.");
    await click(byText("button","Cancel"));
    await until(`!${input}`);
    assert.deepEqual(await read("window.state"),after);
  }
  const outerTab = `document.querySelector('[data-tab-id="${other.id}"]')`;
  for (const [width,height] of [[1080,760],[840,520]]) {
    win.setContentSize(width,height);
    await until(`innerWidth === ${width} && innerHeight === ${height}`);
    await read("window.openQuickSwitcher()");
    await until(`Boolean(${quickSearchExpr}) && Boolean(${newWorkspaceButton})`);
    const rect = expr => read(`(() => {
      const r = (${expr}).getBoundingClientRect(); return [r.x,r.y,r.width,r.height];
    })()`);
    const panel = `(${quickSearchExpr}).parentNode.parentNode`;
    const scroller = `document.querySelector('[data-host-picker-virtual="quick-switcher"]').firstElementChild`;
    const switcherBox = await rect(panel), switcherList = await rect(scroller), button = await rect(newWorkspaceButton);
    assert.deepEqual(switcherBox.slice(0,3),[(width-672)/2,56,672]);
    assert.equal(switcherList[3],Math.min(360,height-224));
    assert.equal(await read(`getComputedStyle((${panel}).parentNode).pointerEvents`),"none");
    assert.equal(await read(`getComputedStyle((${panel}).parentNode).backgroundColor`),"rgba(0, 0, 0, 0)");
    await click(newWorkspaceButton);
    await until(`Boolean(${input}) && !${quickSearchExpr}`);
    const addBox = await rect(`(${input}).parentNode.parentNode`);
    assert.deepEqual(addBox.slice(0,3),switcherBox.slice(0,3));
    await click(outerTab);
    await until(`!${input} && (${outerTab}).dataset.state === "active"`);
    await read("window.openQuickSwitcher()");
    await until(`Boolean(${quickSearchExpr})`);
    await click(`document.querySelector('[data-tab-id="${target.id}"]')`);
    await until(`!${quickSearchExpr} && (${outerTab}).dataset.state === "inactive"`);
    console.log("Electron selector bounds", {width,height,switcherBox,switcherList,button,addBox});
  }
  win.setContentSize(1080,760);

  async function openCreate() {
    await read("window.openQuickSwitcher()");
    const shortcutList = 'document.querySelector("[data-host-picker-virtual=quick-switcher]")';
    const newWorkspace = byText("button", "New Workspace");
    await until(`Boolean(${shortcutList}) && Boolean(${newWorkspace})`);
    assert.equal(await read(`(${shortcutList}).contains(${newWorkspace})`), false);
    const quickSearch = `document.querySelector('input[placeholder="Search hosts or tabs"]')`;
    await click(quickSearch);
    await send("Input.insertText", { text: "nomatchinghost999" });
    await until(`${quickSearch}.value === "nomatchinghost999"`);
    await click(newWorkspace);
    await until(`!${shortcutList} && Boolean(${input}) && document.activeElement === ${input}`);
    assert(await read(`(${input}).parentNode.parentNode.textContent.includes("New Workspace")`));
    await until(`Boolean(${byText("button", "Add")}?.disabled)`);
  }
  await openCreate();
  await click(row("Zulu"));
  await click(byText("button", "Cancel"));
  await until(`!${input}`);
  assert.deepEqual(await read("window.state"), after);
  async function assertCreated(before, expected, expectedTabLabel) {
    await until(`!${input} && window.state.workspaces.length === ${before.workspaces.length + 1}`);
    const state = await read("window.state"), created = state.workspaces.at(-1);
    assert.deepEqual(state.workspaces.slice(0, -1), before.workspaces);
    assert.equal(state.active, created.id);
    assert.equal(created.title, "Workspace");
    assert.equal(created.viewMode, "focus");
    assert.equal(state.sessions.length - before.sessions.length, expected.length);
    assert.deepEqual(created.panes.map(p => p.hostId), expected);
    assert(created.panes.every(p => p.workspaceId === created.id));
    assert.equal(created.focused, created.panes[0].id);
    assert.deepEqual(created.focusOrder, created.panes.map(p => p.id));
    assert.equal(created.rootType, expected.length === 1 ? "pane" : "split");
    if (expected.length > 1) {
      assert.equal(created.direction, "vertical");
      assert.deepEqual(created.sizes, Array(expected.length).fill(1));
    }
    const tab = `document.querySelector('[data-tab-id="${created.id}"]')`;
    await until(`Boolean((${tab})?.querySelector('span[title="${expectedTabLabel}"]'))`);
    return state;
  }
  await openCreate();
  await click(row("Zulu"));
  await click(byText("button", "Add 1"));
  const single = await assertCreated(after, ["zulu"], "Zulu");
  await checkLaunch(single.workspaces.at(-1).panes[0], "create-saved");
  await openCreate();
  await click(row("Alpha"));
  await click(row("Zulu"));
  await click(row("Local Terminal"));
  await key("Enter", "Enter", 13, process.platform === "darwin" ? 4 : 2);
  const multi = await assertCreated(single, ["local-terminal", "zulu", "alpha"], "Local Terminal +2");
  await checkLaunch(multi.workspaces.at(-1).panes[0], "create-temporary");
  try {
    if (process.argv.includes("--focus-drag")) {
      await require("./workspace-focus-reorder-reference.cjs")({read, until, win, sourceId: multi.workspaces.at(-1).id});
    }
    if (bridge) await require("./workspace-copy-reference.cjs")({
      web, dir, read, click, until, byText, bridge, sessions, sourceId: multi.workspaces.at(-1).id,
    });
    if (bridge) await require("./workspace-empty-reference.cjs")({
      read, click, until, byText, input, row, dir, bridge, sessions, web,
    });
  } finally {
    // Keep Electron alive until node-pty has delivered every remaining exit.
    await Promise.all([...sessions].map(([sessionId, session]) => new Promise(resolve => {
      session.proc.onExit(resolve);
      bridge.closeSession({sender: web}, {sessionId});
    })));
  }
  console.log("The fixed Quick Switcher New Workspace button opened the create picker with a nonmatching query. Cancel did not create a workspace.");
  console.log("One and three targets created focus-mode workspaces with automatic tab titles and the first selected-in-Vault-order pane focused.");

}
if (process.versions.electron) {
  const { app } = require("electron");
  exercise().then(() => app.exit(0), error => { console.error(error); app.exit(1); });
} else {
  run().catch(error => { console.error(error); process.exitCode = 1; });
}
