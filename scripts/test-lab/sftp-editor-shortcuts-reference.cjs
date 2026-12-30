const fs = require("node:fs"),
  path = require("node:path"),
  assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
exports.resource = (r, dir, source) => {
  const url = new URL(r.url);
  if (url.pathname === "/bundle.js")
    return new Response(fs.readFileSync(path.join(dir, "bundle.js")), {
      headers: { "Content-Type": "text/javascript" },
    });
  if (url.pathname.startsWith("/monaco/vs/")) {
    const root = path.join(source, "node_modules/monaco-editor/min/vs");
    const file = path.resolve(root, url.pathname.slice(11));
    if (!file.startsWith(root + path.sep) || !fs.existsSync(file))
      return new Response("absent", { status: 404 });
    const type =
      { ".js": "text/javascript", ".css": "text/css", ".ttf": "font/ttf" }[path.extname(file)] ||
      "application/octet-stream";
    return new Response(fs.readFileSync(file), { headers: { "Content-Type": type } });
  }
  return new Response(
    '<style>html,body,#root{height:100%;margin:0}.flex{display:flex}.flex-col{flex-direction:column}.flex-1{flex:1}.relative{position:relative}.absolute{position:absolute}.top-0{top:0}.right-0{right:0}.bottom-0{bottom:0}.inset-0{inset:0}.min-h-0{min-height:0}.h-full{height:100%}.h-screen{height:100vh}.h-10{height:2.5rem}[role=dialog]{position:fixed;inset:6%;background:white;width:88%;height:88%;z-index:20}</style><div id="root"></div><script type="module" src="bundle.js"></script>',
    { headers: { "Content-Type": "text/html" } },
  );
};
exports.register = (electron, load, source, preload) => {
  const { ipcMain } = electron;
  const windows = load("./electron/bridges/windowManager.cjs");
  windows.registerWindowHandlers(ipcMain, electron.nativeTheme);
  ipcMain.handle("netcatty:window:openEditor", (e, payload) =>
    windows.openEditorWindow(
      electron,
      {
        sourceWindow: electron.BrowserWindow.fromWebContents(e.sender),
        sourceWebContents: e.sender,
        electronDir: path.join(source, "electron"),
        preload,
        isMac: false,
        isDev: false,
      },
      payload,
    ),
  );
  ipcMain.handle("netcatty:editorWindow:save", (_e, payload) =>
    windows.saveEditorWindowTab(electron, payload),
  );
  ipcMain.on("netcatty:editorWindow:dirty", (_e, payload) => windows.reportEditorDirty(electron, payload));
};
exports.exercise = async (win, electron, click) => {
  const { BrowserWindow } = electron;
  let web = win.webContents;
  const js = (expr) => web.executeJavaScript(expr);
  async function deadline(fn) {
    const end = Date.now() + 15000;
    while (Date.now() < end) {
      if (await fn()) return;
      await pause(80);
    }
    throw Error("Timed out verifying the SFTP editor window");
  }
  await click("edit-file");
  const hash = () =>
    execFileSync(
      "docker",
      ["exec", process.env.NETCATTY_REFERENCE_CONTAINER, "sha256sum", "/home/nctclone/proof.txt"],
      { encoding: "utf8" },
    ).split(" ")[0];
  const sha = (s) => require("node:crypto").createHash("sha256").update(s).digest("hex");
  async function save(label) {
    const text = "VERIFIED_" + label + "_WRITE";
    await deadline(() =>
      js(
        "Boolean(window.monaco?.editor.getEditors().some(e=>e.getDomNode()?.getBoundingClientRect().width))",
      ),
    );
    const editor = "window.monaco.editor.getEditors().find(e=>e.getDomNode()?.getBoundingClientRect().width)";
    const selection = () =>
      js(
        "(()=>{const e=window.monaco.editor.getEditors().find(e=>e.hasTextFocus());return e?.getModel()?.getValueInRange(e.getSelection());})()",
      );
    const xkey = (k) => execFileSync("xdotool", ["key", "--clearmodifiers", k]);
    win.focus();
    execFileSync("xdotool", ["windowfocus", "--sync", String(win.getNativeWindowHandle().readUInt32LE())]);
    const original = await js(editor + ".getValue()");
    const point = await js(
      "(()=>{const e=" +
        editor +
        ";const r=e.getDomNode().getBoundingClientRect();return [Math.round(r.x+e.getLayoutInfo().contentLeft+5),Math.round(r.y+8)]})()",
    );
    for (const type of ["mouseDown", "mouseUp"])
      web.sendInputEvent({ type, x: point[0], y: point[1], button: "left", clickCount: 1 });
    await js(editor + ".focus()");
    await deadline(() => js(editor + ".hasTextFocus()"));
    xkey("ctrl+a");
    await deadline(async () => (await selection()) === original);
    await web.insertText(text);
    await deadline(() => js(editor + ".getValue()===" + JSON.stringify(text)));
    const initial = hash();
    xkey("ctrl+a");
    await deadline(async () => (await selection()) === text);
    execFileSync("xdotool", ["key", "--clearmodifiers", "ctrl+c"]);
    await pause(180);
    console.log(
      label,
      "selected",
      await selection(),
      "clipboard",
      JSON.stringify(await electron.clipboard.readText()),
    );
    await deadline(async () => (await electron.clipboard.readText()) === text);
    if (label === "DETACHED") await deadline(() => win.getTitle() === "* proof.txt");
    assert.equal(hash(), initial);
    xkey("ctrl+s");
    await deadline(() => hash() === sha(text));
    if (label === "DETACHED") await deadline(() => win.getTitle() === "proof.txt");
    console.log(label, "clipboard and server SHA-256", hash());
    const old = hash();
    xkey("ctrl+a");
    await deadline(async () => (await selection()) === text);
    await web.insertText("UNSAVED_" + label);
    await deadline(() => js(editor + ".getValue()===" + JSON.stringify("UNSAVED_" + label)));
    for (const chord of ["ctrl+shift+s", "ctrl+alt+s", "super+s"]) {
      xkey(chord);
      await pause(350);
      assert.equal(hash(), old, label + " unexpected write from " + chord);
      console.log(label, chord, "server untouched");
    }
    const finding = () =>
      js(editor + ".getContribution('editor.contrib.findController').getState().isRevealed");
    for (const chord of ["ctrl+shift+f", "ctrl+alt+f", "super+f", "ctrl+f"]) {
      await js(editor + ".focus()");
      xkey(chord);
      await pause(200);
      const open = await finding();
      assert.equal(open, chord === "ctrl+f", label + " " + chord);
      if (open) {
        xkey("Escape");
        await deadline(async () => !(await finding()));
      }
    }
  }
  await save("MODAL");
  async function buttonWith(selector) {
    const coords = await js(
      "(()=>{const b=document.querySelector(" +
        JSON.stringify(selector) +
        ").closest('button').getBoundingClientRect();return [Math.round(b.x+b.width/2),Math.round(b.y+b.height/2)];})()",
    );
    const [x, y] = coords;
    for (const type of ["mouseDown", "mouseUp"])
      web.sendInputEvent({ type, x, y, button: "left", clickCount: 1 });
  }
  await buttonWith("button .lucide-maximize-2");
  await deadline(() => js("!document.querySelector('[role=dialog]')"));
  await save("TAB");
  const sourceWindow = win;
  await buttonWith("button .lucide-square-arrow-out-up-right");
  await deadline(() => BrowserWindow.getAllWindows().some((w) => w !== sourceWindow && w.isVisible()));
  win = BrowserWindow.getAllWindows().find((w) => w !== sourceWindow);
  web = win.webContents;
  win.focus();
  await save("DETACHED");
  win.destroy();
  sourceWindow.destroy();
};
