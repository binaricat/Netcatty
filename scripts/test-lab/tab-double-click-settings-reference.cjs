// Run the official settings renderer in fresh Electron windows on a private profile.
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createRequire } = require("node:module");

const options = ["Duplicate session (new connection)", "Copy tab (reuse connection)", "Do nothing"];
const modes = ["duplicate", "copy", "disabled"];

async function serve() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-tab-settings-"));
  try {
    const { createServer } = await import(load.resolve("vite"));
    const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
    const vite = await createServer({ root: source, configFile: false, plugins: [tailwind()], logLevel: "error",
      server: { middlewareMode: true }, optimizeDeps: { noDiscovery: true } });
    try { fs.writeFileSync(path.join(dir,"app.css"), (await vite.transformRequest("/index.css?direct")).code); }
    finally { await vite.close(); }
    const fixture = `
      import React from "react";
      import {createRoot} from "react-dom/client";
      import {AppLockGate} from "./components/AppLockGate";
      import SettingsPage from "./components/SettingsPage";
      createRoot(document.getElementById("root")).render(<AppLockGate>{({settings, appLock})=>
        <SettingsPage settings={settings} appLock={appLock}/>}</AppLockGate>);`;
    load("esbuild").buildSync({
      absWorkingDir: source, stdin: {contents:fixture,resolveDir:source,loader:"jsx"},
      jsx:"automatic",bundle:true,format:"esm",logLevel:"error",outfile:path.join(dir,"app.js"),
      alias: {"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts"),
        "@netcatty/plugin-contract":path.join(source,"packages/plugin-contract/src/index.ts")},
      define: {"process.env.NODE_ENV": '"production"', "import.meta.env": "{}"},
      loader:{".svg":"dataurl",".png":"dataurl",".wasm":"dataurl",".ttf":"dataurl",".woff2":"dataurl",".woff":"dataurl"},
    });
    const html='<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="app.css"></head><body><div id="root"></div><script type="module" src="app.js"></script></body></html>';
    fs.writeFileSync(path.join(dir,"index.html"),html);
    const child = spawn(load("electron"), [__filename, dir, source], { stdio: "inherit" });
    const code = await new Promise((resolve, reject) => { child.on("error", reject); child.on("exit", resolve); });
    assert.equal(code, 0);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}

async function exercise() {
  const { app, BrowserWindow, ipcMain, protocol } = require("electron");
  const load = createRequire(path.join(process.argv[3], "package.json"));
  const {resolvePreloadPath,resolvePreloadWebPreferences} = load("./electron/preloadPath.cjs");
  const preload = resolvePreloadPath(path.join(process.argv[3], "electron"));
  protocol.registerSchemesAsPrivileged([{scheme:"app",privileges:{standard:true,secure:true,supportFetchAPI:true}}]);
  app.setPath("userData", path.join(process.argv[2], "profile"));
  app.on("window-all-closed", () => {});
  await app.whenReady();
  const contentTypes={"/index.html":"text/html","/app.js":"text/javascript","/app.css":"text/css"};
  protocol.handle("app", request=>{
    const resource=new URL(request.url).pathname;
    return contentTypes[resource] ? new Response(fs.readFileSync(path.join(process.argv[2],resource.slice(1))),{headers:{"Content-Type":contentTypes[resource]}}) : new Response(null,{status:404});
  });
  const {createAppLockSettingsStore,canLockFromSettings}=load("./electron/bridges/appLockSettingsStore.cjs");
  const {createAppLockController,createAppLockRuntimeBridge}=load("./electron/bridges/appLockRuntimeBridge.cjs");
  const settingsStore=createAppLockSettingsStore({filePath:path.join(app.getPath("userData"),"app-lock.json"),
    readFile:fs.promises.readFile,writeFile:fs.promises.writeFile,rename:fs.promises.rename});
  const runtimeBridge=createAppLockRuntimeBridge();
  const locked=canLockFromSettings(await settingsStore.load());
  runtimeBridge.initialize({locked,reason:locked?"startup":null,lastActivityAt:Date.now()});
  createAppLockController({runtimeBridge,settingsStore}).registerHandlers(ipcMain);
  const anchor = 'document.querySelector(\'[data-settings-anchor="terminal-tab-double-click"]\')';
  const trigger = anchor + '?.querySelector(\'[role="combobox"]\')';
  const opt = 'Array.from(document.querySelectorAll(\'[role="option"]\'))';
  const pause = ms => new Promise(r => setTimeout(r, ms));
  const promptRow = 'document.querySelector(\'[data-settings-anchor="terminal-force-prompt-new-line"]\')';
  let promptEnabled = false;
  let current = 0;
  for (const desired of [1, 2, 0, null]) {
    const win = new BrowserWindow({ width: 1000, height: 780, show: true, webPreferences:{preload,...resolvePreloadWebPreferences(preload)} });
    const web = win.webContents;
    const read = js => web.executeJavaScript(js);
    async function until(js) {
      const deadline = Date.now() + 15000;
      while (Date.now() < deadline) {
        const value = await read(js);
        if (value) return value;
        await pause(25);
      }
      throw Error("Timed out: " + js + "; window: " + await read('document.body.innerText.slice(0,500)'));
    }
    function key(keyCode, modifiers = []) {
      for (const type of ["keyDown", "keyUp"]) web.sendInputEvent({ type, keyCode, modifiers });
    }
    async function click(js) {
      const { x,y } = await until(`(() => {const el=${js}; if(!el)return; const r=el.getBoundingClientRect(); const x=Math.round(r.x+r.width/2),y=Math.round(r.y+r.height/2); return r.width>0 && r.height>0 && el.contains(document.elementFromPoint(x,y)) && {x,y};})()`);
      for (const type of ["mouseMove", "mouseDown", "mouseUp"]) web.sendInputEvent({type,x,y,button:"left",clickCount:1});
    }
    try {
      await win.loadURL("app://netcatty/index.html#/settings");
      win.focus();
      await click('document.getElementById("settings-search-open")');
      await until('document.activeElement?.tagName === "INPUT"');
      await web.insertText("Prompt on a new line");
      await until('document.activeElement?.getAttribute("aria-activedescendant")?.includes("terminal-force-prompt-new-line")');
      key("Enter");
      await until(promptRow + '?.classList.contains("settings-search-highlight")');
      const promptSwitch = promptRow + '?.querySelector(\'[role="switch"]\')';
      await until('document.activeElement === ' + promptSwitch);
      assert.equal(await read(promptSwitch + '?.getAttribute("aria-checked")'), String(promptEnabled));
      const dimensions = await read(`(() => {
        const control = ${promptSwitch}, track = control.getBoundingClientRect();
        const thumb = control.firstElementChild.getBoundingClientRect();
        return [track.width, track.height, thumb.width, thumb.height];
      })()`);
      assert.deepEqual(dimensions, [36, 20, 16, 16]);
      if (desired !== null) {
        promptEnabled = !promptEnabled;
        key("Space");
        await until(promptSwitch + '?.getAttribute("aria-checked") === "' + String(promptEnabled) + '"');
        await until('JSON.parse(localStorage.getItem("netcatty_term_settings_v1"))?.forcePromptNewLine === ' + promptEnabled);
        console.log("Prompt on a new line", promptEnabled, "focused and saved");
      }
      await click('document.getElementById("settings-search-open")');
      await until('document.activeElement?.tagName === "INPUT"');
      await web.insertText("Tab double-click behavior");
      await until('document.activeElement?.getAttribute("aria-activedescendant")?.includes("terminal-tab-double-click")');
      key("Enter");
      await until(anchor + '?.classList.contains("settings-search-highlight")');
      assert.equal(await until(trigger + '?.textContent?.trim()'), options[current]);
      await until('document.activeElement === ' + trigger);
      const adjacent = await read(`[(${anchor}).previousElementSibling?.dataset.settingsAnchor, (${anchor}).nextElementSibling?.dataset.settingsAnchor]`);
      assert.deepEqual(adjacent, ["terminal-force-prompt-new-line", "terminal-dynamic-tab-title"]);
      if (desired === null) break;
      key("Space");
      await until(opt + '.length === 3');
      assert.deepEqual(await read(opt + '.map(x=>x.innerText.trim())'), options);
      assert.deepEqual(await read(opt + '.map(x=>x.dataset.state)'), options.map((_,i)=>i===current?'checked':'unchecked'));
      if (current === 0) {
        const metrics = await read(`[${trigger}, ...${opt}].map(el => {
          const rect = el.getBoundingClientRect();
          const css = getComputedStyle(el);
          return {width: rect.width, height: rect.height, font: css.fontSize};
        })`);
        assert.equal(metrics[0].height, 36);
        assert(metrics.every(item => item.font === "14px"));
        assert(metrics.slice(1).every(item => item.height === 31.25 && item.width === metrics[0].width - 10));
        console.log("Double-click setting trigger and three options", metrics);
      }
      key("Home");
      await until('document.activeElement === ' + opt + '[0]');
      for (const modifiers of [[], ["shift"]]) {
        key("Tab", modifiers);
        await until('document.activeElement === ' + opt + '[0]');
      }
      for (let index=1; index<=desired; index++) {
        key("Down");
        await until('document.activeElement === ' + opt + '[' + index + ']');
      }
      key("Enter");
      await until(`${trigger}?.textContent?.trim() === ${JSON.stringify(options[desired])}`);
      await until(`JSON.parse(localStorage.getItem("netcatty_term_settings_v1"))?.tabDoubleClickBehavior === ${JSON.stringify(modes[desired])}`);
      console.log("Electron settings", modes[current], "=>", modes[desired], "selected, highlighted, saved");
      current = desired;
    } finally { win.destroy(); }
  }
  console.log("Final setting survived closing and reopening the window.");
}

if (process.versions.electron) exercise().then(() => require("electron").app.exit(0), e => { console.error(e); require("electron").app.exit(1); });
else serve().catch(e => { console.error(e); process.exitCode = 1; });
