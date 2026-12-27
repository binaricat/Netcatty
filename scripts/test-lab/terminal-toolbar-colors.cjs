// Mount the upstream React toolbars and read each button's computed style in Electron.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");

const root = path.resolve(process.argv[2] || path.join(__dirname, "../../../netcatty"));
const sourceRequire = createRequire(path.join(root, "package.json"));
const work = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-toolbar-reference-"));

function sourceProperties(file, pattern) {
  const source = fs.readFileSync(path.join(root, file), "utf8");
  const props = Array.from(source.matchAll(pattern), ([, key, value]) => JSON.stringify(key) + ": " + value);
  assert(props.length > 0, file);
  return props.join(",\n");
}

async function measure() {
  const sleep = () => new Promise(resolve => setTimeout(resolve, 50));
  const snapshot = button => {
    const style = getComputedStyle(button);
    return {
      pressed: button.getAttribute("aria-pressed"),
      background: style.backgroundColor,
      foreground: style.color,
      width: button.getBoundingClientRect().width,
      icon: button.querySelector("svg").getBoundingClientRect().width,
    };
  };
  const result = [];
  for (let i = 0; i < 100 && !document.querySelector("#solarized-light [aria-pressed]"); i++) await sleep();
  for (const theme of ["dracula", "solarized-light"]) {
    for (const label of ["Compose Bar", "Search terminal"]) {
      const button = document.querySelector(`#${theme} [aria-label="${label}"]`);
      const before = snapshot(button);
      button.click();
      await new Promise(resolve => setTimeout(resolve, 220)); // Wait for the button color transition.
      const open = snapshot(button);
      button.click();
      await new Promise(resolve => setTimeout(resolve, 220));
      result.push({ theme, label, before, open, closed: snapshot(button) });
    }
  }
  return result;
}

try {
  const paneVars = sourceProperties("components/Terminal.tsx", /\['(--terminal-ui-[\w-]+)' as never\]: (.+),/g);
  const headerVars = sourceProperties("components/terminal/TerminalView.tsx",
    /\['(--terminal-toolbar-[\w-]+)' as never\]: ('var\(--terminal-ui-[\w-]+\)')/g);
  const fixture = `
    import React, { useState } from "react";
    import { createRoot } from "react-dom/client";
    import { I18nProvider } from "./application/i18n/I18nProvider";
    import { TerminalToolbar } from "./components/terminal/TerminalToolbar";
    import { extraTerminalThemes } from "./infrastructure/config/terminalThemes/extra";
    function Pane({ id }) {
      const [compose, setCompose] = useState(false), [search, setSearch] = useState(false);
      const {background, foreground, cursor} = extraTerminalThemes.find(t => t.id === id).colors;
      return <div id={id} style={{${paneVars}}}><div style={{${headerVars}}}>
        <TerminalToolbar sessionId={id} host={{id, label:id, protocol:"telnet", hostname:"localhost", tags:[]}}
          status="connected" onOpenSFTP={()=>{}} onOpenScripts={()=>{}} onOpenTheme={()=>{}}
          isComposeBarOpen={compose} isSearchOpen={search}
          onToggleComposeBar={()=>setCompose(!compose)} onToggleSearch={()=>setSearch(!search)}/>
      </div></div>;
    }
    createRoot(document.getElementById("app")).render(
      <I18nProvider locale="en"><Pane id="dracula"/><Pane id="solarized-light"/></I18nProvider>
    );`;
  sourceRequire("esbuild").buildSync({
    stdin: { contents: fixture, resolveDir: root, sourcefile: "toolbar-reference.tsx", loader: "tsx" },
    bundle: true, outfile: path.join(work, "window.js"), jsx: "automatic",
    logOverride: { "empty-import-meta": "silent" },
    define: { "process.env.NODE_ENV": '"production"', "import.meta.env.DEV": "false" },
  });
  const assets = path.join(root, "dist/assets");
  const css = fs.readdirSync(assets).filter(name => /^index-[\w-]+\.css$/.test(name));
  assert.equal(css.length, 1, "Build the original renderer first");
  fs.copyFileSync(path.join(assets, css[0]), path.join(work, "original.css"));
  fs.writeFileSync(path.join(work, "index.html"), `<meta http-equiv="Content-Security-Policy" content="default-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:"><link rel="stylesheet" href="original.css"><div id="app"></div><script src="window.js"></script>`);
  fs.writeFileSync(path.join(work, "main.cjs"), `
    const {app, BrowserWindow} = require("electron");
    app.setPath("userData", __dirname + "/profile");
    app.whenReady().then(async () => {
      const w = new BrowserWindow({show:false, width:1200, height:400});
      await w.loadFile(__dirname + "/index.html");
      const data = await w.webContents.executeJavaScript(${JSON.stringify("(" + measure.toString() + ")()")});
      require("node:fs").writeFileSync(__dirname + "/samples.json", JSON.stringify(data));
      app.quit();
    }).catch(error => { console.error(error); app.exit(1); });`);
  execFileSync(sourceRequire("electron"), [path.join(work, "main.cjs")], { timeout: 30000, stdio: "inherit" });
  const samples = JSON.parse(fs.readFileSync(path.join(work, "samples.json"), "utf8"));
  for (const { theme, label, before, open, closed } of samples) {
    assert.equal(before.background, "rgba(0, 0, 0, 0)");
    assert.equal(before.pressed, "false");
    assert.deepEqual(closed, before);
    const expected = theme === "dracula"
      ? "color(srgb 0.793098 0.794824 0.786824)" : "color(srgb 0.527216 0.588471 0.596549)";
    assert.equal(open.background, expected);
    assert.equal(open.pressed, "true");
    assert.equal(open.width, 24);
    assert.equal(open.icon, 12);
    assert.equal(open.foreground, before.foreground);
    console.log(theme, label, open.background);
  }
} finally {
  fs.rmSync(work, { recursive: true, force: true });
}
