const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");

const xdo = (...args) => execFileSync("xdotool", args.map(String), {
  encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], timeout: 3000,
}).trim();

module.exports = async function verify({main, until, pid, tmp, protocol, verifyClear}) {
  assert(["local", "ssh", "telnet"].includes(protocol), "--session-log-ownership=local|ssh|telnet");
  const directory = path.join(tmp, "chosen log folder");
  const pidFile = path.join(tmp, "local-shell.pid");
  const manual = path.join(directory, verifyClear ? "manual_2026-11-28T01-02-03.txt" : "manual.txt");
  fs.mkdirSync(directory);
  const host = {
    id: "session-log-peer", label: "Window log peer", hostname: "127.0.0.1",
    protocol, os: "linux", tags: [],
  };
  if (protocol === "local") {
    Object.assign(host, {hostname: "localhost", localShell: "/bin/bash", localShellArgs: ["--noprofile", "--norc"],
      startupCommand: `printf '%s' "$$" > '${pidFile}'`});
  } else if (protocol === "ssh") {
    assert(process.env.NETCATTY_LOG_SSH_PASSWORD, "Set NETCATTY_LOG_SSH_PASSWORD for the loopback fixture");
    Object.assign(host, {port: Number(process.env.NETCATTY_LOG_SSH_PORT || 22222),
      username: process.env.NETCATTY_LOG_SSH_USER || "testuser", password: process.env.NETCATTY_LOG_SSH_PASSWORD,
      authMethod: "password"});
  } else {
    host.port = Number(process.env.NETCATTY_LOG_TELNET_PORT || 22223);
  }

  await until("Vault", () => main("!!document.querySelector('[data-tab-id=vault]')"));
  for (const [key, value] of Object.entries({
    netcatty_hosts_v1: JSON.stringify([host]), netcatty_session_logs_dir_v1: directory,
    netcatty_session_logs_format_v1: "txt", netcatty_session_logs_enabled_v1: "true",
  })) {
    await main(`localStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(value)})`);
  }
  await main("location.reload(); true");

  async function click(name, element, button = "left") {
    const [x, y] = await until(name, () => main(`(() => {
      const el = ${element};
      if (!el || el.disabled) return;
      const r = el.getBoundingClientRect();
      return r.width && r.height && [r.x + r.width / 2, r.y + r.height / 2];
    })()`));
    for (const type of ["mousePressed", "mouseReleased"]) {
      await main.send("Input.dispatchMouseEvent", {type, x, y, button, clickCount: 1});
    }
  }
  const button = name => `[...document.querySelectorAll('button')].find(b =>
    [b.title, b.getAttribute('aria-label'), b.textContent.trim()].includes(${JSON.stringify(name)}))`;
  const tabs = "[...document.querySelectorAll('[data-tab-id]')].map(el => el.dataset.tabId)";
  await until("saved host", () => main("!!document.querySelector('[data-host-id=session-log-peer]')"));
  const before = await main(tabs);
  await click("saved host label", `[...document.querySelectorAll('[data-host-id=session-log-peer] span')]
    .find(e => e.textContent.trim() === 'Window log peer')`);
  const id = await until("one new terminal", async () => {
    const created = (await main(tabs)).filter(t => !before.includes(t));
    return created.length === 1 && created[0];
  });
  const request = method => main(`window.netcatty.${method}({sessionId:${JSON.stringify(id)}})`);
  const status = () => request("getManualSessionLogStatus");
  async function prepared() {
    const result = await request("prepareSessionLog");
    assert.equal(result.success, true, result.error);
    return result.filePath;
  }
  if (protocol === "ssh") {
    const phase = await until("loopback SSH host key or saved log", async () => {
      if ((await status()).hasSessionLog) return "connected";
      return (await main(`!!(${button("Add and continue")})`)) && "key";
    });
    if (phase === "key") await click("accept loopback fixture key", button("Add and continue"));
  }
  await until("automatic recording", async () => (await status()).hasSessionLog);
  assert.equal((await status()).isLogging, false);
  assert(await main(`!!(${button("Start session log")})`));
  const first = await prepared();
  const autoFolder = {local:"Local", ssh:host.label, telnet:host.hostname}[protocol];
  assert.equal(path.dirname(first), path.join(directory, autoFolder));
  assert.equal(path.extname(first), ".txt");

  async function input(command) {
    await click("focus terminal grid", `[...document.querySelectorAll('.xterm-screen')].find(e => {
      const r=e.getBoundingClientRect(); return r.width && r.height && r.left>=0 && r.left<innerWidth;
    })`);
    await until("actual xterm input", () => main("document.activeElement?.classList.contains('xterm-helper-textarea')"));
    await main.send("Input.insertText", {text:command});
    for (const type of ["keyDown", "keyUp"]) {
      await main.send("Input.dispatchKeyEvent", {type, key:"Enter", code:"Enter", windowsVirtualKeyCode:13});
    }
  }
  const telnet = {
    before:["uname", "netcatty-gpui-test-host telnet-stub 1.0"],
    during:["help", "commands: help, uname, echo <msg>, quit"],
    after:["log-stage-after", "echo: log-stage-after"],
  };
  function marker(stage) {
    return protocol === "telnet" ? telnet[stage][1] : `wire-${stage}-executed`;
  }
  const contains = (file, stage) => fs.readFileSync(file, "utf8").includes(marker(stage));
  async function mark(stage, ...files) {
    // The shell command itself never contains the resulting contiguous output marker.
    const command = protocol === "telnet" ? telnet[stage][0] : `printf 'wire-%s-%s\\n' '${stage}' executed`;
    await input(command);
    await until("server output " + stage, () => files.every(f => contains(f,stage)));
  }
  async function stop() {
    await click("Stop session log", button("Stop session log"));
    await until("manual writer finalized", async () => !(await status()).isLogging);
    assert.equal(await prepared(), manual);
  }

  await mark("before", first);
  await click("Start session log", button("Start session log"));
  const chooser = await until("Save File belonging to this Electron process", () =>
    xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", "^Save File$").split(/\s+/)[0]);
  // GTK's filename entry and default Save action, on the private test display.
  await delay(550);
  xdo("windowfocus", "--sync", chooser, "mousemove", "--window", chooser, 500, 24, "click", 1);
  xdo("key", "ctrl+a"); xdo("type", "--clearmodifiers", "--", manual); xdo("key", "Return");
  await delay(500);
  try {
    if (xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", "^Save File$").split(/\s+/).includes(chooser)) {
      xdo("windowfocus", "--sync", chooser, "key", "alt+s");
    }
  } catch { /* The chooser already confirmed the file. */ }
  await until("manual and automatic recording in the same tab", async () => (await status()).isLogging);
  assert.equal(await prepared(), manual);
  await mark("during", first, manual);
  assert(!contains(manual,"before"));
  if (verifyClear) {
    return await verifyClear({directory, first, manual, mark});
  }

  if (protocol === "local") {
    const shellPid = () => Number(fs.readFileSync(pidFile, "utf8"));
    async function exitShell() {
      const previous = shellPid();
      assert(Number.isInteger(previous) && previous > 0);
      await input("exit 7");
      await until("shell exited", () => {
        try { process.kill(previous, 0); return false; } catch (error) { return error.code === "ESRCH"; }
      });
      return previous;
    }
    async function reconnect(previous) {
      // The stock name has second precision. Ensure this dial has a distinct filename.
      const clock = Math.floor(Date.now()/1000);
      await until("next filename second", () => Math.floor(Date.now()/1000) > clock);
      await click("original terminal tab", `document.querySelector(${JSON.stringify('[data-tab-id="'+id+'"]')})`, "right");
      await click("Reconnect", `[...document.querySelectorAll('[role="menuitem"]')].find(e => e.textContent.trim()==='Reconnect')`);
      await until("new Bash process in the same tab", () => shellPid() > 0 && shellPid() !== previous);
    }
    const firstPid = await exitShell();
    assert((await status()).isLogging);
    assert.equal(await prepared(), manual);
    await reconnect(firstPid);
    assert((await status()).isLogging);
    const second = await until("second automatic file", () =>
      fs.readdirSync(path.dirname(first)).map(n=>path.join(path.dirname(first),n)).find(f=>f!==first));
    await mark("reconnected", second, manual);
    assert(!contains(first, "reconnected"));
    assert(!contains(second, "during"));
    const secondPid = await exitShell();
    await stop();
    await reconnect(secondPid);
    const third = await prepared();
    assert.equal(path.dirname(third), path.dirname(first));
    assert(![first,second].includes(third));
    await mark("after", third);
    assert(!contains(second,"after") && !contains(first,"after") && !contains(manual,"after"));
    console.log("Local Bash PTYs: manual continued across reconnect, stopped after shell exit, three automatic files remained independent.");
  } else {
    await stop();
    await mark("after", first);
    assert(!contains(manual,"after"));
    console.log(protocol, "loopback: one tab, simultaneous automatic/manual files, automatic continued after manual Stop; directory", autoFolder);
  }
};
