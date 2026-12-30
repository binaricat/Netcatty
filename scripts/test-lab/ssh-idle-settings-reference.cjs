// Run with Node and an installed Electron reference checkout. A display is required.
const assert = require("node:assert/strict");
const {
  execFileSync
} = require("node:child_process");
const fs = require("node:fs");
const {
  createRequire
} = require("node:module");
const os = require("node:os");
const path = require("node:path");
async function buildAndRun() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const {
    createServer
  } = await import(load.resolve("vite"));
  const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ssh-idle-settings-"));
  try {
    const server = await createServer({
      root: source,
      configFile: false,
      plugins: [tailwind()],
      logLevel: "error",
      server: {
        middlewareMode: true,
        hmr: false
      },
      optimizeDeps: {
        noDiscovery: true
      }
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
        contents: `import React from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {Tabs} from "@/components/ui/tabs";
import {TooltipProvider} from "@/components/ui/tooltip";
import SettingsFileAssociationsTab from "@/components/settings/tabs/SettingsFileAssociationsTab";
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Tabs value="file-associations"><SettingsFileAssociationsTab/></Tabs></TooltipProvider></I18nProvider>);
`,
        resolveDir: source,
        loader: "jsx"
      },
      jsx: "automatic",
      bundle: true,
      format: "esm",
      logLevel: "error",
      define: {
        "process.env.NODE_ENV": '"production"'
      },
      loader: {
        ".svg": "dataurl",
        ".png": "dataurl",
        ".wasm": "dataurl"
      },
      outfile: path.join(dir, "bundle.js")
    });
    fs.writeFileSync(path.join(dir, "index.html"), '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="app.css">' + '<div id="root"></div><script type="module" src="bundle.js"></script>');
    execFileSync(load("electron"), [__filename, dir, source], {
      stdio: "inherit",
      timeout: 210000
    });
  } finally {
    fs.rmSync(dir, {
      recursive: true,
      force: true
    });
  }
}
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
async function wait(label, read) {
  const deadline = Date.now() + 10000;
  do {
    const v = await read();
    if (v) return v;
    await pause(65);
  } while (Date.now() < deadline);
  throw Error("Timed out waiting for " + label);
}
async function run() {
  const {
    app,
    BrowserWindow,
    ipcMain,
    nativeTheme,
    protocol,
    net
  } = require("electron");
  protocol.registerSchemesAsPrivileged([{
    scheme: "app",
    privileges: {
      standard: true,
      secure: true,
      supportFetchAPI: true
    }
  }]);
  const [dir, src] = process.argv.slice(2);
  const load = createRequire(path.join(src, "package.json"));
  app.setPath("userData", path.join(dir, "profile"));
  await app.whenReady();
  load("./electron/bridges/windowManager.cjs").registerWindowHandlers(ipcMain, nativeTheme);
  protocol.handle("app", request => {
    const name = new URL(request.url).pathname.slice(1);
    if (!["index.html", "app.css", "bundle.js"].includes(name)) return new Response("", {
      status: 404
    });
    return net.fetch(require("node:url").pathToFileURL(path.join(dir, name)).href);
  });
  const pool = load("./electron/bridges/sshConnectionPool.cjs");
  const {
    Server,
    Client
  } = load("ssh2");
  const win = new BrowserWindow({
    width: 1100,
    height: 900,
    webPreferences: {
      preload: path.join(src, "electron/preload.cjs"),
      sandbox: false,
      contextIsolation: true
    }
  });
  const web = win.webContents;
  web.on("console-message", (_event, _level, message) => {
    if (message.includes("Error")) console.log("renderer:", message.slice(0, 210));
  });
  const updates = [];
  ipcMain.on("netcatty:settings:changed", (evt, p) => {
    if (evt.sender.id === web.id && p.key === pool.STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS) updates.push(p.value);
  });
  await win.loadURL("app://netcatty/index.html");
  win.focus();
  const read = s => web.executeJavaScript(s);
  await wait("stock Settings initial TTL", () => updates.includes(300000));
  console.log("Settings mounted, default IPC", pool.getDefaultTransportIdleTtlMs());
  async function setTtl(label, value) {
    const selector = '[data-setting-anchor-id="sftp-transport-idle-ttl"] [role="combobox"],#sftp-transport-idle-ttl [role="combobox"],[data-settings-anchor="sftp-transport-idle-ttl"] [role="combobox"]';
    const target = await read('(()=>{let e=document.querySelector(' + JSON.stringify(selector) + ');if(!e)e=[...document.querySelectorAll("[role=combobox]")].find(e=>/minutes|minute|quit/i.test(e.innerText));return e&&e.outerHTML.slice(0,180)})()');
    assert(target, "TTL selector absent");
    await read('(()=>{const e=document.querySelector(' + JSON.stringify(selector) + ') || [...document.querySelectorAll("[role=combobox]")].find(e=>/minutes|minute|quit/i.test(e.innerText));e.scrollIntoView({block:"center"});e.focus()})()');
    const key = name => execFileSync("xdotool", ["key", "--clearmodifiers", name]);
    key("Return");
    await wait("TTL options", () => read("!!document.querySelector('[role=option]')"));
    const labels = await read("[...document.querySelectorAll('[role=option]')].map(e=>e.innerText.trim())");
    const index = labels.findIndex(l => value === 0 ? /quit|never/i.test(l) : l === label);
    assert(index >= 0, labels.join(", "));
    key("Home");
    await pause(70);
    for (let i = 0; i < index; i++) {
      key("Down");
      await pause(45);
    }
    key("Return");
    await wait("real renderer settings IPC " + value, () => updates.at(-1) === value && pool.getDefaultTransportIdleTtlMs() === value);
    assert.equal(await read("Number(localStorage.getItem(" + JSON.stringify(pool.STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS) + "))"), value);
    console.log("Settings window saved and sent TTL", value);
  }
  const live = new Map(),
    accepted = [];
  const password = require("node:crypto").randomBytes(24).toString("hex");
  const key = require("node:crypto").generateKeyPairSync("rsa", {
    modulusLength: 2048
  }).privateKey.export({
    format: "pem",
    type: "pkcs1"
  });
  const server = new Server({
    hostKeys: [key]
  }, client => {
    const id = accepted.length + 1;
    accepted.push(id);
    live.set(id, client);
    client.on("error", () => {}).on("authentication", auth => auth.method === "password" && auth.password === password ? auth.accept() : auth.reject(["password"])).on("ready", () => client.on("session", accept => {
      const s = accept();
      s.on("exec", (take, _reject, details) => {
        const ch = take();
        ch.write(id + " " + details.command);
        ch.exit(0);
        ch.end();
      });
      s.on("pty", take => take?.());
      s.on("shell", take => {
        const ch = take();
        ch.on("data", data => ch.write(data));
      });
    })).on("close", () => live.delete(id));
  });
  await new Promise(r => server.listen(0, "127.0.0.1", r));
  async function dial(user) {
    const conn = new Client();
    const port = server.address().port;
    const ready = new Promise((resolve, reject) => conn.once("ready", resolve).once("error", reject));
    conn.connect({
      host: "127.0.0.1",
      port,
      username: user,
      password
    });
    await ready;
    const transport = pool.createTransport({
      conn,
      endpoint: {
        host: "127.0.0.1",
        port,
        username: user
      }
    });
    return {
      transport,
      conn,
      id: accepted.at(-1)
    };
  }
  async function echo(row, marker) {
    const text = await new Promise((resolve, reject) => row.conn.exec(marker, (error, ch) => {
      if (error) return reject(error);
      let output = "";
      ch.on("data", d => output += d);
      ch.on("close", () => resolve(output));
    }));
    assert.equal(text, row.id + " " + marker);
  }
  const borrow = r => pool.borrowTransport(r.transport, {
    kind: "shell"
  });
  const release = lease => pool.returnTransport(lease.leaseId);
  try {
    await setTtl("15 minutes", 900000);
    await setTtl("30 minutes", 1800000);
    await setTtl("5 minutes", 300000);
    await setTtl("1 minute", 60000);
    const a = await dial("active"),
      b = await dial("finite");
    const l1 = borrow(a),
      l2 = borrow(a),
      lb = borrow(b);
    const shell = await new Promise((resolve, reject) => a.conn.shell((err, ch) => err ? reject(err) : resolve(ch)));
    async function shellEcho(marker) {
      const read = new Promise(resolve => shell.once("data", data => resolve(data.toString())));
      shell.write(marker);
      assert.equal(await read, marker);
    }
    await shellEcho("before idle");
    await echo(a, "first");
    release(l1);
    release(lb);
    assert.equal(a.transport.leases.size, 1);
    assert.equal(b.transport.state, "idle");
    const began = Date.now();
    await pause(60500);
    await wait("one-minute inactive SSH closed by peer", () => !live.has(b.id));
    assert(live.has(a.id));
    await shellEcho("active past one minute");
    console.log("finite SSH expired; active lease kept same connection", Date.now() - began, "ms");
    await setTtl("Until app quit", 0);
    const c = await dial("never"),
      d = await dial("expired-on-change");
    release(borrow(c));
    release(borrow(d));
    assert.equal(c.transport.idleDeadlineAt, null);
    assert.equal(d.transport.idleDeadlineAt, null);
    const parked = Date.now();
    await pause(60600);
    assert(live.has(c.id) && live.has(d.id));
    assert.strictEqual(pool.findTransportById(c.transport.id), c.transport);
    const reuse = borrow(c);
    await echo(c, "same socket after Never");
    assert.equal(accepted.length, 4);
    await setTtl("1 minute", 60000);
    await wait("existing parked SSH expired immediately using its original idle time", () => !live.has(d.id));
    assert(live.has(a.id) && live.has(c.id));
    await echo(a, "kept active");
    await echo(c, "kept reborrowed");
    release(reuse);
    assert.equal(c.transport.idleDeadlineAt - c.transport.idleSince, 60000);
    console.log("Never reused original SSH and shortening expired only the previously idle connection", Date.now() - parked, "ms");
    shell.end();
    release(l2);
  } finally {
    pool.discardAllTransports();
    for (const conn of live.values()) conn.end();
    server.close();
    win.destroy();
  }
  app.exit(0);
}
if (process.versions.electron) run().catch(e => {
  console.error(e);
  require("electron").app.exit(1);
});else buildAndRun().catch(e => {
  console.error(e);
  process.exitCode = 1;
});
