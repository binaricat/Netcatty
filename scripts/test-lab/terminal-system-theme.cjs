// Exercise the reference settings and terminal hooks in an isolated Electron process.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");

const root = path.resolve(process.argv[2] || path.join(__dirname, "../../../netcatty"));
const sourceRequire = createRequire(path.join(root, "package.json"));
const work = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-system-theme-"));

const fixture = `
  import React from 'react';
  import {createRoot} from 'react-dom/client';
  import {useSettingsState} from './application/state/useSettingsState';
  import {useThemeRuntime} from './application/state/useThemeRuntime';
  function Probe() {
    const settings = useSettingsState({enableSettingsSync:false, enableSystemEffects:false});
    const runtime = useThemeRuntime(settings);
    const host = {id:"probe", theme:"dracula", themeOverride:true};
    const current = runtime.resolveFocusedAppearance({host, isEphemeral:false}).theme;
    window.choose = (mode, follow) => {
      settings.setTheme(mode);
      settings.setFollowAppTerminalTheme(follow);
      settings.setCustomAccent("120 100% 50%");
      settings.setAccentMode("custom");
    };
    return <output>{JSON.stringify([settings.resolvedTheme, current.id, current.colors.background, current.colors.cursor])}</output>;
  }
  createRoot(document.getElementById("root")).render(<Probe/>);`;

async function runElectron() {
  const { app, nativeTheme, BrowserWindow } = require("electron");
  app.setPath("userData", __dirname + "/profile");
  await app.whenReady();
  const window = new BrowserWindow({ show: false });
  await window.loadFile(__dirname + "/index.html");
  async function read(mode, follow, expected) {
    const sleep = () => new Promise(resolve => setTimeout(resolve, 20));
    for (let i = 0; i < 100 && !globalThis.choose; i++) await sleep();
    globalThis.choose(mode, follow);
    for (let i = 0; i < 100; i++) {
      const value = JSON.parse(document.querySelector("output").textContent);
      if (value.join("|").toLowerCase() === expected.join("|")) return value;
      await sleep();
    }
    throw Error(document.body.innerText);
  }
  const rows = [
    ["dark", "system", true, ["dark", "ui-midnight", "#141822", "#00ff00"]],
    ["light", "system", true, ["light", "ui-snow", "#f1f4f8", "#00ff00"]],
    ["light", "dark", true, ["dark", "ui-midnight", "#141822", "#00ff00"]],
    ["light", "system", false, ["light", "dracula", "#282a36", "#00ff00"]],
    ["dark", "system", false, ["dark", "dracula", "#282a36", "#00ff00"]],
  ];
  for (const [system, mode, follow, expected] of rows) {
    nativeTheme.themeSource = system;
    const args = [mode, follow, expected].map(value => JSON.stringify(value)).join(",");
    const value = await window.webContents.executeJavaScript("(" + read.toString() + ")(" + args + ")");
    console.log(JSON.stringify(value));
  }
  app.quit();
}

try {
  sourceRequire("esbuild").buildSync({
    stdin: { contents: fixture, sourcefile: "system-theme.tsx", resolveDir: root, loader: "tsx" },
    bundle: true, outfile: path.join(work, "window.js"), jsx: "automatic",
    define: { "process.env.NODE_ENV": '"production"', "import.meta.env": "{}" },
  });
  fs.writeFileSync(path.join(work, "index.html"),
    '<meta http-equiv="Content-Security-Policy" content="default-src \'self\'; style-src \'self\' \'unsafe-inline\'"><div id="root"></div><script src="window.js"></script>');
  fs.writeFileSync(path.join(work, "main.cjs"), "(" + runElectron.toString()
    + ')().catch(error => {console.error(error); require("electron").app.exit(1);});');
  const result = execFileSync(sourceRequire("electron"), [path.join(work, "main.cjs")], {
    timeout: 30000, encoding: "utf8",
  });
  assert.equal(result.trim().split("\n").length, 5);
  process.stdout.write(result);
} finally {
  fs.rmSync(work, { recursive: true, force: true });
}
