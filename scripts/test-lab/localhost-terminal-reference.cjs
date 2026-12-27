const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync, spawn} = require("node:child_process");
const {once} = require("node:events");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, until, tmp, pid}) => {
  const spec = JSON.parse(process.env.NETCATTY_LOCALHOST_REFERENCE);
  const mode = process.env.NETCATTY_LOCALHOST_CASE;
  const panelRetry = mode === "reconnect-panel";
  const cwd = path.join(tmp, "configured directory");
  const startup = path.join(tmp, "startup");
  fs.mkdirSync(cwd);
  const quote = value => "'" + value.replaceAll("'", "'\\''") + "'";
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8"}).trim();
  const log = () => spec.probe ? fs.readFileSync(spec.probe, "utf8")
    : execFileSync("docker", ["exec", spec.container, "cat", "/tmp/remote-copy-sshd.log"], {encoding:"utf8"});
  const count = (value, fragment) => value.split(fragment).length - 1;
  const host = {id:"loopback", label:"Loopback shell", hostname:panelRetry?"127.0.0.1":"localhost", protocol:"ssh",
    port:panelRetry?spec.closedPort:spec.port,
    username:"nctclone", password:spec.password, authMethod:"password", os:"linux", tags:[],
    startupCommand:"echo local > " + quote(startup)};
  const hosts = [host, {...host, id:"numeric", label:"Numeric SSH", hostname:"127.0.0.1", startupCommand:""},
    {...host, id:"upper", label:"Uppercase SSH", hostname:"LOCALHOST", startupCommand:""}];
  if (mode === "drop") hosts.push({...host, id:"drop-local", label:"Explicit local drop", protocol:"local",
    localShell:"/bin/bash", localStartDir:cwd, startupCommand:""});
  await until("Vault home", () => main("!!document.querySelector('[data-tab-id=vault]')"));
  const items = {netcatty_hosts_v1:hosts, netcatty_term_settings_v1:{localShell:"/bin/sh", localStartDir:cwd,
    startupCommandDelayMs:0, verifyHostKeys:false}, netcatty_vault_hosts_view_mode_v1:"grid"};
  for (const [key, value] of Object.entries(items)) {
    await main(`localStorage.setItem(${JSON.stringify(key)},${JSON.stringify(typeof value === "string" ? value : JSON.stringify(value))})`);
  }
  await main("location.reload();true");
  const xid = await until("Electron X11 window", () => xdo("search", "--onlyvisible", "--pid", pid, "--name", ".*").split("\n").at(-1));
  xdo("windowfocus", "--sync", xid);
  const key = (...keys) => xdo("key", "--clearmodifiers", ...keys);
  const type = value => xdo("type", "--clearmodifiers", "--delay", "3", "--", value);
  const el = selector => `document.querySelector(${JSON.stringify(selector)})`;
  const button = label => `[...document.querySelectorAll('button')].find(e=>e.offsetWidth&&e.innerText.trim()===${JSON.stringify(label)})`;
  const screen = "[...document.querySelectorAll('.xterm-screen')].find(e=>e.offsetWidth&&e.getBoundingClientRect().x>=0&&e.checkVisibility())";
  async function click(label, selector, mouse = 1) {
    const xy = await until(label, () => main(`(()=>{const e=(${selector});if(!e)return;e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();return r.width&&r.height&&[r.x+r.width/2,r.y+r.height/2].map(Math.floor)})()`));
    xdo("mousemove", "--window", xid, ...xy, "click", mouse);
  }
  const card = id => el(`[data-host-id=${id}]`);
  async function report(label, sshCount = 0) {
    await click("visible terminal for " + label, screen);
    const marker = path.join(tmp, label);
    const command = '{ echo "$$"; tty; pwd -P; readlink /proc/$$/exe; echo "$SSH_CONNECTION"; } > ' + quote(marker);
    const result = await until(label + " processed physical terminal input", async () => {
      if (fs.existsSync(marker) && fs.readFileSync(marker, "utf8").split("\n").length >= 6) return fs.readFileSync(marker,"utf8");
      key("ctrl+u");
      type(command);
      key("Return");
      await delay(400);
    });
    const [shellPid, tty, directory, executable, connection] = result.split("\n");
    assert(fs.existsSync(`/proc/${shellPid}/status`));
    assert.match(tty, /^\/dev\/pts\/\d+$/);
    assert.equal(directory, cwd);
    assert.match(executable, /\/bash$/);
    assert.equal(connection, "");
    assert.equal(count(log(), "Connection from "), sshCount);
    console.log(label, "local PID", shellPid, tty, "system Bash and Settings cwd, SSH connections", sshCount);
    return shellPid;
  }

  await click("saved localhost card", card("loopback"));
  let firstPid;
  if (!panelRetry) {
    if (mode !== "drop") {
      await until("saved startup command reached local PTY", () => fs.existsSync(startup));
      assert.equal(fs.readFileSync(startup,"utf8"), "local\n");
    }
    firstPid = await report("vault-connect");
    const tab = await main(`(()=>{const e=document.querySelector('[data-tab-id][data-active="true"]');
      const r=e?.getBoundingClientRect();return r&&[r.width,r.height]})()`);
    if (tab) console.log("Electron SSH tab", tab.join(" x "));
  }

  if (mode === "drop") {
    const fixture = spec.drop;
    const readFile = name => fs.existsSync(name) ? fs.readFileSync(name, "utf8") : "";
    async function dragFile(verify, paths = [fixture.source]) {
      const point = await until("visible terminal drop surface", () => main(`(()=>{
        const r=(${screen})?.getBoundingClientRect();return r&&[r.x+r.width/2,r.y+r.height/2].map(Math.floor);
      })()`));
      const gtk = spawn("/usr/bin/python3", [path.join(__dirname, "terminal-drop-x11.py"), "--drag-source", ...paths],
        {stdio:["ignore", "pipe", "inherit"]});
      const exit = once(gtk, "exit");
      try {
        const [line] = await Promise.race([
          once(gtk.stdout, "data"),
          exit.then(([code, signal]) => { throw new Error(`GTK drag source exited before mapping (${code ?? signal})`); }),
        ]);
        const source = parseInt(line.toString(), 10);
        assert(Number.isInteger(source));
        xdo("windowraise", source, "mousemove", "--window", source, 25, 25, "mousedown", 1, "sleep", ".2",
          "mousemove", "--window", source, 110, 50, "sleep", ".2",
          "mousemove", "--window", xid, point[0], point[1] - 30, "sleep", ".2",
          "mousemove", "--window", xid, ...point, "sleep", ".3", "mouseup", 1);
        await verify();
      } finally {
        gtk.kill();
        await exit;
      }
    }
    type(fixture.setup);
    key("Return");
    await until("Bash installed the real rz wrapper", () => fs.existsSync(fixture.ready));
    try {
      await dragFile(() => until("rz received the same file on the inferred local PTY", () => readFile(fixture.output) === fixture.contents));
    } catch (error) {
      console.log(readFile(fixture.commands));
      throw error;
    }
    assert.match(readFile(fixture.receipt), /^\/dev\/pts\/\d+\n$/);
    await click("Vault tab", el("[data-tab-id=vault]"));
    await click("explicit Local card", card("drop-local"));
    await report("explicit-local-drop");
    type("nctdrop(){ printf '%s\\n' \"$@\" > " + quote(fixture.local) + "; }; touch " + quote(fixture.localReady));
    key("Return");
    await until("explicit Local installed the path recorder", () => fs.existsSync(fixture.localReady));
    type("nctdrop ");
    await dragFile(async () => {
      await delay(500);
      key("Return");
      await until("explicit Local sent one path to Bash", () => readFile(fixture.local) === fixture.source + "\n");
    });
    type(fixture.rawCommand);
    key("Return");
    await until("foreground reader took control of the PTY", () => fs.existsSync(fixture.rawReady));
    await dragFile(async () => {
      await until("foreground reader captured the drop", () => fs.existsSync(fixture.rawReceipt));
      assert.equal(readFile(fixture.rawReceipt), '"' + fixture.source + '"');
    }, [fixture.source, fixture.source]);
    assert.equal(count(log(), "Connection from "), 0);
    console.log("GTK sent bytes over ZMODEM for SSH localhost and one path to explicit Local's Bash and foreground reader");
    return;
  }

  if (mode === "reconnect" || panelRetry) {
    const active = el('[data-tab-id][data-active="true"]');
    const id = await main(`${active}.dataset.tabId`);
    const menu = label => `[...document.querySelectorAll('[role=menuitem]')].find(e=>e.offsetWidth&&e.innerText.includes(${JSON.stringify(label)}))`;
    async function editHost(from, to, changePort) {
      await click("Vault tab", el("[data-tab-id=vault]"));
      await click("saved host card", card("loopback"), 3);
      await click("Edit host action", menu("Edit"));
      const panel = el('[data-section=host-details-panel]');
      const field = value => `Array.from(${panel}?.querySelectorAll('input') || []).find(e=>e.value===${JSON.stringify(String(value))})`;
      await click("host field", field(from));
      key("ctrl+a");
      type(to);
      await until("edited host value in the form", () => main(`document.activeElement.value===${JSON.stringify(to)}`));
      if (changePort) {
        await click("SSH port", field(spec.port));
        key("ctrl+a");
        type(String(spec.secondPort));
        await until("edited SSH port in the form", () => main(`document.activeElement.value===${JSON.stringify(String(spec.secondPort))}`));
      }
      const save = `${panel}?.querySelector('button[aria-label=Save]:not(:disabled)')`;
      const point = await until("visible Save button", () => main(`(()=>{const e=(${save});if(!e)return;
        const r=e.getBoundingClientRect(),x=r.x+r.width/2,y=r.y+r.height/2;
        return e.contains(document.elementFromPoint(x,y))&&{x,y};})()`));
      for (const type of ["mousePressed","mouseReleased"]) {
        await main.send("Input.dispatchMouseEvent", {type, button:"left", clickCount:1, ...point});
      }
      await until("host editor closed after Save", () => main(`!${panel}`));
      await until("Vault card shows the saved address", () => main(`Boolean(${card("loopback")}?.innerText.includes(${JSON.stringify(to)}))`));
      await click("source terminal tab", el(`[data-tab-id=${JSON.stringify(id)}]`));
    }
    if (panelRetry) {
      const retry = button("Start over");
      const size = await until("visible Start over after a failed connection", () => main(`(()=>{
        const e=${retry};const r=e?.getBoundingClientRect();return r&&[r.width,r.height]})()`));
      await editHost("127.0.0.1", "localhost", false);
      await click("Start over in the initial connection panel", retry);
      await report("panel-retry");
      assert.equal(await main(`${active}.dataset.tabId`), id);
      console.log("Electron connection panel Start over", size.join(" x "), "kept the same tab");
      return;
    }
    await editHost("localhost", "127.0.0.1", true);
    await click("terminal tab context menu", active, 3);
    await click("Reconnect menu action", menu("Reconnect"));
    await until("Reconnect caused SSH authentication or key prompt", async () => {
      if (count(log(), "Accepted password for nctclone") === 1) return true;
      if (await main(`!!(${button("Add and continue")})`)) await click("accept disposable key", button("Add and continue"));
    });
    const socket = log().split("\n").filter(line => line.includes("Connection from "));
    assert.equal(socket.length, 1);
    assert.match(socket[0], / port 22(?:\s|$)/);
    assert.equal(await main(`${active}.dataset.tabId`), id);
    await until("old PTY stopped", () => !fs.existsSync(`/proc/${firstPid}/status`));
    console.log("Reconnect established a fresh SSH login on the original session port and tab");
    await editHost("127.0.0.1", "localhost", false);
    await click("Disconnect control", `[...document.querySelectorAll('button')].find(e=>e.offsetWidth&&e.getAttribute('aria-label')==='Disconnect')`);
    await until("disconnected terminal Enter hint", () => main("!!document.querySelector('[data-terminal-disconnected-notice]')"));
    await click("disconnected terminal canvas", screen);
    key("Return");
    const lastPid = await report("after-retry", 1);
    assert.notEqual(lastPid, firstPid);
    assert.equal(await main(`${active}.dataset.tabId`), id);
    return;
  }

  if (mode === "quick") {
    key("ctrl+j");
    const input = await until("focused Quick Switch entry", () => main("document.activeElement instanceof HTMLInputElement && document.activeElement.placeholder"));
    assert.match(input, /search|ssh/i);
    type(`ssh -p ${spec.port} nctclone@localhost`);
    key("Return");
    for (let step = 0; step < 3; step++) await click("Quick Connect step " + (step + 1), button("Continue"));
    await report("quick-command");
    return;
  }

  for (const [index, id] of ["numeric", "upper"].entries()) {
    await click("Vault tab", el("[data-tab-id=vault]"));
    await click("saved card " + id, card(id));
    const expected = index + 1;
    await until(id + " reached OpenSSH", () => count(log(), "Connection from ") === expected);
    await until("remote authentication or disposable key prompt", async () => {
      if (count(log(), "Accepted password for nctclone") === expected) return true;
      if (await main(`!!(${button("Add and continue")})`)) await click("accept disposable key", button("Add and continue"));
    });
    console.log(id, "authenticated over real OpenSSH");
  }
};
