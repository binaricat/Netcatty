const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({makeWindow, click, until, dialIds, dir}) => {
  const transport = process.env.NETCATTY_SSH_SELECTION_LAB;
  const device = process.env.NETCATTY_TRANSPORT_DEVICE_REFERENCE;
  const server = process.env[`NETCATTY_${transport.toUpperCase()}_LAB`];
  const user = transport === "mosh" ? "moshlab" : "etlab";
  const logPath = transport === "mosh" ? "/tmp/mosh-ssh.log" : "/tmp/et-sshd";
  const remoteRead = filename => execFileSync("docker", ["exec", server, "sh", "-c",
    'test ! -f "$1" || cat "$1"', "proof", filename], {encoding:"utf8"}).trim();
  const win = await makeWindow("choices=1");
  const web = win.webContents;
  const read = source => web.executeJavaScript(source);
  const button = label => click(win, `[...document.querySelectorAll('button')].find(e=>e.textContent===${JSON.stringify(label)})`);
  async function focus(id, label) {
    await button(label);
    const field = `document.querySelector('[data-session-id=${id}]:not([inert]) .xterm-helper-textarea')`;
    await until(label + " has an active terminal", () => read(`Boolean(${field})`));
    // The first fit and focus handoff finish after the sidebar activates an already-connected Mosh pane.
    await delay(650);
    await read(`${field}.focus()`);
  }
  async function send(id, label, command) {
    await focus(id, label);
    await web.debugger.sendCommand("Input.insertText", {text:command});
    for (const type of ["keyDown", "keyUp"]) {
      await web.debugger.sendCommand("Input.dispatchKeyEvent", {type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
    }
  }
  try {
    assert.deepEqual(dialIds, []);
    await button("Hydrate");
    const snapshot = await read("window.cold()");
    assert.deepEqual(snapshot.choices, [
      {id:"inherited", protocol:"ssh", ...(transport === "et" ? {moshEnabled:false} : {})},
      {id:"explicit", protocol:"ssh", moshEnabled:false, etEnabled:false},
    ]);
    await until("both restored terminal transports connected", async () => {
      const state = await read("window.cold()");
      return state.statuses.inherited === "connected" && state.statuses.explicit === "connected";
    });
    const expectedDials = [["explicit", "netcatty:local:start"], ["inherited", `netcatty:${transport}:start`]];
    assert.deepEqual(dialIds.slice().sort(), expectedDials);
    const marker = "/tmp/netcatty-ssh-selection-proof";
    const command = `{ id -un; tty; echo yes; } > ${marker}`;
    await send("inherited", "Inherited transport", command);
    const proof = await until("physical input reached the inherited transport", async () => {
      const output = remoteRead(marker);
      if (output.endsWith("\nyes")) return output;
      await send("inherited", "Inherited transport", command);
    });
    assert.match(proof, new RegExp(`^${user}\\n/dev/pts/\\d+\\nyes$`));
    assert(remoteRead(logPath).includes("Accepted password for " + user));
    const local = path.join(dir,"explicit-ssh-local-proof");
    await send("explicit", "Explicit SSH", `printf '%s\\n' "$$" "$(tty)" > '${local}'`);
    const [pid, tty] = (await until("physical input reached the explicit local PTY", () => fs.existsSync(local)
      && fs.readFileSync(local,"utf8"))).trim().split("\n");
    assert(fs.existsSync(`/proc/${pid}/status`));
    assert.match(tty, /^\/dev\/pts\/\d+$/);
    assert.deepEqual(dialIds.slice().sort(), expectedDials);
    console.log(transport, "used the actual daemon", proof, "while explicit false/false kept local PID", pid, tty);
    if (device) {
      const xdo = (...args) => execFileSync("xdotool", args, {encoding:"utf8"}).trim();
      const xid = xdo("search", "--onlyvisible", "--pid", String(process.pid), "--name", ".*").split("\n").at(-1);
      xdo("windowfocus", "--sync", xid);
      const file = "/tmp/netcatty-device-proof";
      await send("inherited", "Inherited transport", `PS1='nct@lab:~$ '; nctdevice(){ printf '%s\\n' "$*" > ${file}; }; nctdevice ready`);
      await until("recording prompt", () => remoteRead(file) === "ready");
      xdo("type", "--clearmodifiers", "--delay", "58", "--", "nctdevice witness-l");
      await until("history suggestion", () => read(`Array.from(document.querySelectorAll('span'))
        .some(n => n.offsetWidth && n.textContent === 'nctdevice witness-linux')`));
      xdo("key", "Down");
      await delay(500);
      xdo("type", "--clearmodifiers", "--delay", "58", "--", " plus");
      xdo("key", "Return");
      const actual = await until("command received", () => {
        const value = remoteRead(file);
        return value !== "ready" && value;
      });
      assert.equal(actual, device === "detected" ? "witness-l plus" : "witness-linux plus");
      console.log(transport, device, "received", actual);
    }
  } finally {
    win.destroy();
  }
};
