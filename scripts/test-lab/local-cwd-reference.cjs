// Linux Electron reference. Requires a display and the checkout's compiled node-pty addon.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");

function run() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-local-cwd-"));
  try {
    fs.writeFileSync(path.join(dir, "preload.cjs"), `
      const { contextBridge, ipcRenderer } = require("electron");
      contextBridge.exposeInMainWorld("reference", { launch: name => ipcRenderer.invoke("reference:launch", name) });
    `);
    fs.writeFileSync(path.join(dir, "index.html"), `<!doctype html><button id="launch">Launch local shell</button>
      <script>launch.onclick = () => { window.completed = window.reference.launch(launch.dataset.case); };</script>`);
    execFileSync(load("electron"), [__filename, dir, source], {
      cwd: dir, env: { ...process.env, TMPDIR: dir, LC_ALL: "C" }, stdio: "inherit", timeout: 90000,
    });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

async function exercise() {
  if (process.platform !== "linux") throw Error("This reference exercises Linux node-pty and POSIX directory permissions.");
  const electron = require("electron");
  const { app, BrowserWindow, ipcMain } = electron;
  const [dir, source] = process.argv.slice(2);
  app.setPath("userData", path.join(dir, "profile"));
  await app.whenReady();
  const window = new BrowserWindow({ show: true, webPreferences: { preload: path.join(dir, "preload.cjs"), sandbox: true } });
  const web = window.webContents;
  const bridge = require(path.join(source, "electron", "bridges", "terminalBridge.cjs"));
  const sessions = new Map();
  bridge.init({ sessions, electronModule: electron });
  const parentHome = fs.realpathSync(os.homedir());
  const childHome = path.join(dir, "child-home");
  const valid = path.join(dir, "valid");
  const locked = path.join(dir, "no-search");
  const plainFile = path.join(dir, "file.txt");
  for (const pathname of [childHome, valid, locked, path.join(locked, "inside")]) fs.mkdirSync(pathname);
  fs.writeFileSync(plainFile, "not a directory");
  fs.symlinkSync(valid, path.join(dir, "alias"));
  assert.notEqual(childHome, parentHome);
  const cases = [
    ["unset", undefined, parentHome],
    ["empty", "", parentHome],
    ["tilde", "~", parentHome],
    ["tilde with child path", "~/" + path.relative(parentHome, valid), valid],
    ["absolute", valid, valid],
    ["relative to parent process", "valid", valid],
    ["symlink directory", "alias", valid],
    ["missing", path.join(dir, "missing"), parentHome],
    ["ordinary file", plainFile, parentHome],
  ];
  if (process.getuid() !== 0) {
    fs.chmodSync(locked, 0);
    cases.push(["directory itself denies traversal", locked, null]);
    cases.push(["unsearchable parent", path.join(locked, "inside"), parentHome]);
  }
  try {
    ipcMain.handle("reference:launch", async (event, name) => {
      assert.equal(event.sender, web);
      const entry = cases.find(([label]) => label === name);
      assert(entry, name);
      const { sessionId } = await bridge.startLocalSession(event, {
        sessionId: "cwd-" + cases.indexOf(entry), shell: "/bin/sh",
        shellArgs: ["-c", 'printf "CWD=%s\\nCHILD_HOME=%s\\n" "$(pwd -P)" "$HOME"; tty'],
        cwd: entry[1], env: { HOME: childHome }, rows: 30, cols: 100,
      });
      const pty = sessions.get(sessionId).proc;
      let output = "";
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(Error("Timed out reading real PTY for " + name)), 5000);
        pty.onData(chunk => { output += chunk.toString(); });
        pty.onExit(({exitCode}) => { clearTimeout(timer); resolve({exitCode, output}); });
      });
    });
    web.debugger.attach("1.3");
    await window.loadFile(path.join(dir, "index.html"));
    window.focus();
    for (const [name, , expected] of cases) {
      const point = await web.executeJavaScript(`(() => {
        const button = document.querySelector("button");
        window.completed = null;
        button.dataset.case = ${JSON.stringify(name)};
        const b = button.getBoundingClientRect();
        return {x: b.x+b.width/2, y: b.y+b.height/2};
      })()`);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await web.debugger.sendCommand("Input.dispatchMouseEvent", {type, button: "left", clickCount: 1, ...point});
      }
      const {exitCode, output} = await web.executeJavaScript("window.completed");
      const lines = output.replaceAll("\r", "").trim().split("\n");
      if (expected === null) {
        assert.equal(exitCode, 1);
        assert.match(output, /chdir.*permission denied/i);
      } else {
        assert.equal(exitCode, 0, output);
        assert.deepEqual(lines.slice(0, 2), ["CWD=" + expected, "CHILD_HOME=" + childHome]);
        assert.match(lines[2], /^\/dev\/pts\/\d+$/);
      }
      console.log(name, expected === null ? "failed chdir with EACCES and exit 1" : "ran in " + expected);
    }
  } finally {
    fs.chmodSync(locked, 0o700);
    bridge.cleanupAllSessions();
    window.close();
  }
}

if (process.versions.electron) {
  const { app } = require("electron");
  exercise().then(() => app.exit(0), error => { console.error(error); app.exit(1); });
} else {
  run();
}
