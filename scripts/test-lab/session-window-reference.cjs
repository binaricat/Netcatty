// Run on a 1440x1000 X11 display with the pinned Electron checkout and its Vite build.
const assert = require("node:assert/strict");
const {execFileSync, spawn} = require("node:child_process");
const {once} = require("node:events");
const fs = require("node:fs");
const {createRequire} = require("node:module");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");

async function until(description, check) {
  const deadline = Date.now() + 30000;
  let lastError;
  while (Date.now() < deadline) {
    try {
      const value = await check();
      if (value) return value;
    } catch (error) {
      lastError = error;
    }
    await delay(100);
  }
  throw new Error("Timed out waiting for " + description, {cause: lastError});
}

async function availablePort() {
  const server = net.createServer();
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return port;
}

async function run() {
  if (!process.argv[2]) throw new Error("Pass an Electron checkout and optionally its built renderer directory");
  const checkout = path.resolve(process.argv[2]);
  const assets = path.resolve(process.argv[3] || path.join(checkout, "dist"));
  assert(fs.existsSync(path.join(assets, "index.html")), "Build the pinned renderer with vite build first");
  const load = createRequire(path.join(checkout, "package.json"));
  const WebSocket = load("ws");
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-session-window-"));
  const children = [];
  const clients = [];
  try {
    const env = {...process.env};
    if (process.env.NETCATTY_SFTP_MODAL_KEYS === "1") {
      env.HOME = path.join(tmp, "modal-local-home");
      fs.mkdirSync(env.HOME);
      process.env.NETCATTY_MODAL_PROBE_LOCAL = path.join(env.HOME, "local-marker.txt");
      fs.writeFileSync(process.env.NETCATTY_MODAL_PROBE_LOCAL, "modal original");
    }
    for (const name of ["XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR"]) {
      env[name] = path.join(tmp, name);
      fs.mkdirSync(env[name], {mode: 0o700});
    }
    const lifecycle = process.argv.includes("--ssh-idle-ttl");
    const firstNote = process.argv.find(arg => arg.startsWith("--first-note="));
    const clipboardFormats = process.argv.includes("--local-clipboard-formats");
    const fidoKeygen = process.argv.includes("--fido-keygen");
    if (fidoKeygen) {
      env.NETCATTY_FIDO_TRACE = path.join(tmp, "keygen.jsonl");
      env.NETCATTY_SSH_KEYGEN_PATH = path.join(__dirname, "fido-keygen-trace.py");
    }
    const firstIdentity = process.argv.find(arg => arg.startsWith("--first-identity="));
    const pathCompletion = process.argv.includes("--ssh-path-completion");
    const localhostTerminal = process.argv.includes("--localhost-terminal");
    const release = localhostTerminal || process.argv.includes("--jump-picker") || process.argv.includes("--snippet-runtime") || process.argv.includes("--snippet-shortcut-conflicts") || process.argv.some(arg => arg.startsWith("--settings-window-keys=")) || pathCompletion || process.argv.includes("--shortcut-editor") || fidoKeygen || Boolean(firstIdentity) || clipboardFormats || Boolean(firstNote) || process.argv.includes("--move-broadcast") || process.argv.includes("--broadcast-targets") || lifecycle || process.argv.includes("--peer-ssh") || process.argv.includes("--peer-serial") || Boolean(process.env.NETCATTY_SFTP_LAST_SPEC || process.env.NETCATTY_SFTP_SIDEBAR_SPEC) || process.env.NETCATTY_STOP_CASE === "peer-primary-close";
    let rendererApp = checkout;
    let rendererPort;
    if (release) {
      // Use the release protocol for every window so preferences share one origin.
      rendererApp = path.join(tmp, "app");
      fs.mkdirSync(rendererApp);
      for (const name of fs.readdirSync(checkout)) {
        if (![".git", "electron", "dist"].includes(name)) {
          fs.symlinkSync(path.join(checkout, name), path.join(rendererApp, name));
        }
      }
      fs.cpSync(path.join(checkout, "electron"), path.join(rendererApp, "electron"), {recursive: true});
      const dist = path.join(rendererApp, "dist");
      if (process.env.NETCATTY_TOOLS_FORWARDED_SAVE === "1" && !fs.existsSync(path.join(assets, "monaco", "vs"))) {
        // A Vite-only fixture build needs the same local Monaco files as the packaged editor.
        fs.mkdirSync(dist);
        for (const name of fs.readdirSync(assets).filter(name => name !== "monaco")) {
          fs.symlinkSync(path.join(assets, name), path.join(dist, name));
        }
        fs.mkdirSync(path.join(dist, "monaco"));
        fs.symlinkSync(path.join(checkout, "node_modules", "monaco-editor", "min", "vs"), path.join(dist, "monaco", "vs"));
      } else {
        fs.symlinkSync(assets, dist);
      }
      delete env.VITE_DEV_SERVER_URL;
    } else {
      rendererPort = await availablePort();
      env.VITE_DEV_SERVER_URL = "http://127.0.0.1:" + rendererPort;
      children.push(spawn("python3", ["-m", "http.server", String(rendererPort), "--bind", "127.0.0.1", "--directory", assets], {stdio:"ignore"}));
      await until("built renderer", async () => (await fetch(env.VITE_DEV_SERVER_URL)).ok);
    }
    const attached = new Set();
    let debugPort;
    async function launch() {
      debugPort = await availablePort();
      const child = spawn(load("electron"), [rendererApp, "--no-sandbox", "--disable-gpu", "--remote-debugging-port=" + debugPort],
        {cwd: rendererApp, env, stdio:"ignore"});
      children.push(child);
      return {child, main:await attach("")};
    }

    async function attach(route) {
      const page = await until("page " + route, async () => {
        const pages = await (await fetch("http://127.0.0.1:" + debugPort + "/json/list")).json();
        return pages.find(p => !attached.has(p.id) && p.type === "page" && (release ? new URL(p.url).protocol === "app:" : new URL(p.url).port === String(rendererPort)) && new URL(p.url).hash === route);
      });
      attached.add(page.id);
      const socket = new WebSocket(page.webSocketDebuggerUrl);
      clients.push(socket);
      await once(socket, "open");
      let sequence = 0;
      const send = (method,params) => new Promise((resolve, reject) => {
        const id = ++sequence;
        function receive(raw) {
          const message = JSON.parse(raw);
          if (message.id !== id) return;
          socket.off("message", receive);
          const failure = message.error || message.result.exceptionDetails;
          if (failure) reject(new Error(JSON.stringify(failure)));
          else resolve(message.result);
        }
        socket.on("message", receive);
        socket.send(JSON.stringify({id,method,params}));
      });
      const evaluate = async expression => (await send("Runtime.evaluate",{expression,awaitPromise:true,returnByValue:true})).result.value;
      evaluate.send = send;
      return evaluate;
    }

    const snapshot = `({
      route: location.hash,
      size: [outerWidth, outerHeight],
      screen: [screen.width, screen.height],
      tabs: [...document.querySelectorAll("[data-tab-id]")].map(e => e.dataset.tabId),
      labels: [...document.querySelectorAll("button")].map(e => e.title || e.getAttribute("aria-label") || e.innerText)
    })`;
    const {child, main} = await launch();
    if (localhostTerminal) {
      return await require("./localhost-terminal-reference.cjs")({main, until, tmp, pid:child.pid});
    }
    if (pathCompletion) {
      return await require("./terminal-path-completion-reference.cjs")({main, until, pid: child.pid});
    }
    if (process.argv.includes("--move-broadcast")) {
      return await require("./terminal-move-broadcast-reference.cjs")({main, attach, until, tmp, pid:child.pid});
    }
    if (process.argv.includes("--broadcast-targets")) {
      return await require("./terminal-broadcast-reference.cjs")({main, until, tmp, pid:child.pid});
    }
    if (process.argv.includes("--peer-serial")) {
      return await require("./peer-serial-reference.cjs")({main, attach, until, pid: child.pid});
    }
    if (process.argv.includes("--peer-ssh")) {
      return await require("./peer-ssh-reference.cjs")({main, attach, until});
    }
    if (process.argv.includes("--session-log-clear")) {
      return await require("./session-log-ownership-reference.cjs")({
        main, until, pid: child.pid, tmp, protocol: "local",
        verifyClear: detail => require("./session-log-clear-reference.cjs")({main, attach, until, pid: child.pid, tmp, ...detail}),
      });
    }
    const logProtocol = process.argv.find(arg => arg.startsWith("--session-log-ownership="));
    if (logProtocol) {
      return await require("./session-log-ownership-reference.cjs")({
        main, until, pid: child.pid, tmp, protocol: logProtocol.slice("--session-log-ownership=".length),
      });
    }
    if (process.argv.includes("--snippet-runtime")) {
      return await require("./snippet-runtime-reference.cjs")({main, attach, until, tmp, pid: child.pid});
    }
    if (process.argv.includes("--snippet-shortcut-conflicts")) {
      return await require("./snippet-shortcut-conflicts-reference.cjs")({main, attach, until, pid: child.pid});
    }
    const settingsClose = process.argv.find(arg => arg.startsWith("--settings-window-keys="));
    if (settingsClose) {
      const closing = settingsClose.split("=")[1];
      assert(["primary", "secondary"].includes(closing));
      return await require("./settings-window-keys-reference.cjs")({main, attach, until, pid: child.pid, closing});
    }
    if (process.argv.includes("--shortcut-editor")) {
      return await require("./settings-shortcut-editor-reference.cjs")({main, attach, until, pid: child.pid,
        relaunch: async () => {
          const exited = once(child, "exit");
          await main("void window.netcatty.quitApp()");
          await exited;
          return launch();
        },
      });
    }
    if (process.argv.includes("--session-log-settings")) {
      return await require("./session-log-settings-reference.cjs")({main, attach, until, pid: child.pid, tmp});
    }
    if (process.env.NETCATTY_SFTP_SIDEBAR_SPEC) {
      return await require("./sftp-sidebar-lifecycle-reference.cjs")(main, until, child.pid, attach);
    }
    if (process.env.NETCATTY_SFTP_LAST_SPEC) {
      return await require("./sftp-last-tab-reference.cjs")(main, until, child.pid);
    }
    if (clipboardFormats) return await require("./pty-file-clipboard-reference.cjs")({main, child, until, tmp});
    if (fidoKeygen) return await require("./fido-keygen-release-reference.cjs")({child, main, until, trace:env.NETCATTY_FIDO_TRACE});
    if (firstIdentity) {
      return await require("./first-identity-release-reference.cjs")({
        child, main, until, launch, attach, mode:firstIdentity.slice("--first-identity=".length),
      });
    }
    if (firstNote) {
      return await require("./first-note-release-reference.cjs")({
        child, main, until, launch, tmp, mode:firstNote.slice("--first-note=".length),
        sidebar:process.argv.includes("--notes-sidebar"),
      });
    }
    if (lifecycle) {
      return await require("./ssh-idle-lifecycle-reference.cjs")({launchAgain:launch, child, main, until, load});
    }
    if (process.argv.includes("--jump-picker")) return await require("./jump-picker-reference.cjs")(main, until);
    if (process.argv.includes("--nested-width")) {
      return await require("./nested-editor-width-reference.cjs")(main, until, child.pid);
    }
    if (process.argv.includes("--select-focus")) {
      return await require("./select-focus-reference.cjs")(main, until);
    }
    if (process.argv.includes("--group-save-target")) {
      await until("main Vault mounted", () => main("!!document.querySelector('[data-tab-id=vault]')"));
      return await require("./group-save-target-reference.cjs")(main, until, child.pid);
    }
    if (process.env.NETCATTY_STOP_SPEC) {
      return await require("./port-forward-stop-reference.cjs")(main, until, child.pid, attach);
    }
    if (process.env.NETCATTY_DESKTOP_PROBE_SPEC) {
      return await require("./desktop-host-probe-reference.cjs")(main, until, children.at(-1).pid);
    }
    if (process.env.NETCATTY_TEST_FORWARD_SPEC) {
      return await require("./port-forward-hostkey-reference.cjs")(main, until, children.at(-1).pid);
    }
    const hostEditorWidths = process.env.NETCATTY_TEST_HOST_EDITOR_WIDTHS === "1";
    const original = await until("main Vault and SFTP tabs", async () => {
      const state = await main(snapshot);
      return state.tabs.includes("sftp") && state.tabs.includes("vault") && state;
    });
    assert.deepEqual(original.screen, (process.env.NETCATTY_TEST_PEER_VAULT_TARGETS === "1" || process.env.NETCATTY_TEST_PEER_HOST_TREE === "1" || hostEditorWidths) ? [2880, 1000] : [1440, 1000]);
    assert.deepEqual(original.size, [1400, 900]);
    const vaultTargets = process.env.NETCATTY_TEST_PEER_VAULT_TARGETS === "1"
      ? require("./peer-vault-reference.cjs")
      : null;
    if (vaultTargets) await vaultTargets.seed(main, until);
    const hostTree = (process.env.NETCATTY_TEST_PEER_HOST_TREE === "1" || hostEditorWidths)
      ? require("./host-tree-reference.cjs")
      : null;
    if (hostTree) await hostTree.seed(main, until, hostEditorWidths);
    const sourceSession = {id:"fixture-local",protocol:"local",hostId:"fixture-host",hostLabel:"Route check",
      hostname:"localhost",username:"",localShell:"/bin/sh",status:"connected"};
    const open = (method, payload) => main("window.netcatty." + method + "(" + JSON.stringify(payload) + ")");
    assert.equal((await open("openSessionInNewWindow", {title:"Route check",sourceSession,localShellType:"posix"})).success, true);
    const peer = await attach("#/session-window");
    const copied = await until("Vault, SFTP and cloned local session in the peer window", async () => {
      const state = await peer(snapshot);
      return state.tabs.includes("vault") && state.tabs.includes("sftp") && state.tabs.length === 3 && state;
    });
    assert.deepEqual(copied.size, [1400, 900]);
    assert(copied.labels.includes("File Transfers"));
    assert.deepEqual((await main(snapshot)).tabs, original.tabs);

    if (hostTree) {
      await hostTree.run(peer, attach, until, child.pid, open, sourceSession, hostEditorWidths ? main : null);
      return;
    }
    if (vaultTargets) {
      await vaultTargets.run(main, peer, until, children.at(-1).pid);
      return;
    }
    if (process.env.NETCATTY_TEST_SESSION_LOCK === "1") {
      await require("./peer-lock-reference.cjs")({
        main, peer, attach, until, sourceSession, open, pid:children.at(-1).pid, debugPort,
      });
      return;
    }

    assert.equal((await open("openTerminalPopup", {title:"Popup route check",popupId:"fixture-popup",
      startupCommand:"",parentSessionId:sourceSession.id,sourceSession})).success, true);
    const popup = await attach("#/terminal-popup");
    const terminal = await until("terminal popup window controls", async () => {
      const state = await popup(snapshot);
      return state.labels.includes("Close") && state;
    });
    assert.deepEqual(terminal.size, [920, 580]);
    assert.deepEqual(terminal.tabs, []);
    if (process.env.NETCATTY_TEST_WINDOW_TITLES === "1") {
      const pid = children.at(-1).pid;
      const xdo = (...args) => execFileSync("xdotool", args.map(String), {
        encoding: "utf8", stdio: ["ignore", "pipe", "ignore"]
      }).trim();
      const windowFor = name => until("X11 window " + name, () => {
        const ids = xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", ".*").split(/\s+/);
        return ids.find(id => xdo("getwindowname", id) === name);
      });
      const title = async (id, name) => {
        await until("X11 title " + name, () => xdo("getwindowname", id) === name);
        console.log("Window", id, name);
      };
      const clickTab = async (page, id, tabId) => {
        const coords = await page(`(() => {
          const tab = document.querySelector('[data-tab-id="' + ${JSON.stringify(tabId)} + '"]');
          const r = tab.getBoundingClientRect();
          return [r.x + r.width / 2, r.y + r.height / 2];
        })()`);
        xdo("windowraise", id, "windowfocus", "--sync", id, "mousemove", "--window", id,
          ...coords.map(Math.floor), "click", 1);
      };
      const mainId = await windowFor("Vaults");
      const peerId = await windowFor("Route check");
      const popupId = await windowFor("Popup route check");
      for (const [page, id] of [[main, mainId], [peer, peerId]]) {
        await clickTab(page, id, "sftp");
        await title(id, "SFTP");
        await clickTab(page, id, "vault");
        await title(id, "Vaults");
      }
      await clickTab(peer, peerId, copied.tabs.find(id => !["vault", "sftp"].includes(id)));
      await title(peerId, "Route check");
      const tab = {editorId:"title-clean", sessionId:sourceSession.id, sftpTabId:"fixture-sftp",
        hostId:"fixture-host", remotePath:"/tmp/probe.txt", fileName:"probe.txt", languageId:"plaintext",
        content:"clean", baselineContent:"clean", wordWrap:false, viewState:null};
      assert.equal((await open("openEditorWindow", tab)).success, true);
      const editor = await windowFor("probe.txt");
      await title(editor, "probe.txt");
      const dirty = {...tab, editorId:"title-dirty", remotePath:"/tmp/changed.txt", fileName:"changed.txt",
        content:"changed before detaching"};
      assert.equal((await open("openEditorWindow", dirty)).success, true);
      await title(editor, "* changed.txt");
      await title(mainId, "Vaults");
      await title(peerId, "Route check");
      await title(popupId, "Popup route check");
      const password = "window title fixture";
      await open("requestAppLockPasswordChange", {nextPassword:password});
      await open("requestAppLockEnable");
      await open("setAppLockRuntimeLocked", "manual");
      for (const id of [mainId, peerId, popupId, editor]) await title(id, "Netcatty");
      await open("requestAppLockUnlock", password);
      await title(mainId, "Vaults");
      await title(peerId, "Route check");
      await title(popupId, "Popup route check");
      await title(editor, "* changed.txt");
      const closed = await open("closeEditorWindowTabs", {editorIds:[tab.editorId,dirty.editorId], force:true});
      assert.equal(closed.cancelled, false);
    }
    for (const state of [original, copied, terminal]) {
      console.log(state.route || "main", state.size.join("×"), state.tabs, state.labels.filter(Boolean).slice(0,10));
    }
  } finally {
    for (const socket of clients) socket.close();
    for (const child of children.reverse()) {
      if (child.exitCode === null && child.signalCode === null) {
        const exited = once(child, "exit");
        child.kill();
        const force = setTimeout(() => child.kill("SIGKILL"), 3000);
        try {
          await exited;
        } finally {
          clearTimeout(force);
        }
      }
    }
    fs.rmSync(tmp, {recursive:true,force:true});
  }
}

run().catch(error => {console.error(error); process.exitCode = 1;});
