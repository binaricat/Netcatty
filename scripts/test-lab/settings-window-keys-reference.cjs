const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, attach, until, pid, closing}) => {
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {
    encoding: "utf8", stdio: ["ignore", "pipe", "ignore"],
  }).trim();
  function windows(title = ".*") {
    try { return xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", title).split(/\s+/); }
    catch { return []; }
  }
  const settingsWindows = () => windows("^netcatty Settings$");
  async function click(page, xid, selector) {
    const point = await until("visible " + selector, () => page(`(() => {
      const node = ${selector};
      node?.scrollIntoView({block:"center"});
      const rect = node?.getBoundingClientRect();
      return rect?.width && [Math.round(rect.x + rect.width/2), Math.round(rect.y + rect.height/2)];
    })()`));
    xdo("windowraise", xid, "windowfocus", "--sync", xid, "mousemove", "--window", xid, ...point, "click", 1);
    await delay(150);
  }
  const field = "[...document.querySelectorAll('input')].find(n=>n.placeholder.includes('Find a host'))";
  const gear = "[...document.querySelectorAll('button')].find(n=>n.getBoundingClientRect().width && n.querySelector('svg.lucide-settings'))";
  const first = await until("main Vault XID", () => windows("Vault")[0]);
  const sourceSession = {id:"shortcut-source",protocol:"local",hostId:"key-local",hostLabel:"Open Settings test",hostname:"localhost",username:"",localShell:"/bin/bash",status:"connected"};
  const result = await main("window.netcatty.openSessionInNewWindow(" + JSON.stringify({title:"Open Settings test",sourceSession,localShellType:"posix"}) + ")");
  assert.equal(result.success, true);
  const peer = await attach("#/session-window");
  const second = await until("second session XID", () => windows().find(id => id !== first));
  await click(main, first, field);
  assert.equal(await main("document.activeElement.placeholder.includes('Find a host')"), true);
  xdo("key", "--clearmodifiers", "ctrl+comma");
  await delay(500);
  assert.deepEqual(settingsWindows(), []);
  await click(peer, second, "document.querySelector('.xterm-screen')");
  assert.equal(await peer("document.activeElement.matches('textarea.xterm-helper-textarea')"), true);
  xdo("key", "--clearmodifiers", "ctrl+comma");
  const original = await until("Settings opened from physical Bash key", () => settingsWindows()[0]);
  const settings = await attach("#/settings");
  await click(main, first, gear);
  assert.deepEqual(settingsWindows(), [original]);
  console.log("Vault input kept Ctrl+,; Bash opened Settings; primary toolbar reused peer Settings", original);

  const dead = closing === "primary" ? first : second;
  const live = closing === "primary" ? second : first;
  const survivor = closing === "primary" ? peer : main;
  xdo("windowraise", dead, "windowfocus", "--sync", dead);
  execFileSync("/usr/bin/python3", ["-c",
    "import sys;from types import SimpleNamespace;from native_x11 import X11Window;X11Window.request_close(SimpleNamespace(window=sys.argv[1]))", dead],
    {cwd:__dirname});
  await until("closed " + closing + ", retained other session", () => !windows().includes(dead) && windows().includes(live));
  if (closing === "primary") {
    await until("closing primary also hid Settings", () => !settingsWindows().length);
    await click(survivor, live, gear);
    await until("surviving peer reopened Settings", () => settingsWindows().length === 1);
  } else {
    assert.deepEqual(settingsWindows(), [original]);
  }
  const active = settingsWindows()[0];
  const editor = active === original ? settings : await attach("#/settings");
  await click(editor, active, "[...document.querySelectorAll('[role=tab]')].find(n=>n.innerText==='Shortcuts')");
  await click(editor, active, "[...document.querySelectorAll('span')].find(n=>n.innerText==='Quick Switch').parentElement.querySelector('[aria-label=\"Add shortcut\"]')");
  xdo("key", "--clearmodifiers", "ctrl+shift+F9");
  await until("surviving shell sees Settings edit", () => survivor("JSON.parse(localStorage.getItem('netcatty_custom_key_bindings_v1')||'{}').bindings?.['quick-switch']?.extra?.[0]?.pc==='Ctrl + Shift + F9'"));
  xdo("windowraise", live, "windowfocus", "--sync", live, "key", "--clearmodifiers", "ctrl+shift+F9");
  await until("surviving shell dispatches new chord", () => survivor("!!document.querySelector('input[placeholder=\"Search hosts or tabs\"]')"));
  console.log("Closed", closing, "surviving shell", live, "editable Settings", active, "saved shortcut dispatched");
};
