const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

exports.test = async ({makeWindow, until, click, dialIds}) => {
  const container = process.env.NETCATTY_MOSH_LAB;
  const deleted = process.env.NETCATTY_MOSH_DELETED === "1";
  const containerCommand = (...args) => execFileSync("docker", ["exec", container, ...args], {encoding: "utf8"});
  const log = () => containerCommand("cat", "/tmp/mosh-ssh.log");
  const marker = "/tmp/netcatty-mosh-proof";
  for (const enabled of [false, true]) {
    const query = new URLSearchParams(enabled ? {} : {off: "1"});
    if (deleted) query.set("deleted", "1");
    const win = await makeWindow(query.toString()), web = win.webContents;
    const read = expression => web.executeJavaScript(expression);
    const model = () => read("window.cold()");
    const button = name => click(win, `[...document.querySelectorAll("button")].find(e=>e.textContent===${JSON.stringify(name)})`);
    const field = `document.querySelector('[data-session-id="mosh"]:not([inert]) .xterm-helper-textarea')`;
    const enter = async () => {
      for (const type of ["keyDown", "keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent", {
        type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13,
      });
    };
    try {
      await sleep(600);
      assert.deepEqual(dialIds, []);
      await button("Hydrate");
      if (!enabled) {
        await sleep(800);
        assert.deepEqual(dialIds, []);
        assert.deepEqual((await model()).statuses, {});
        continue;
      }
      if (deleted) {
        await until("background SSH bootstrap", () => log().includes("Connection from 127.0.0.1"));
        assert.ok(!log().includes("Accepted password for moshlab"));
      } else {
        await until("background Mosh connected", async () => (await model()).statuses.mosh === "connected");
      }
      assert.equal((await model()).active, "vault");
      assert.deepEqual(dialIds, ["mosh"]);
      await button("Mosh");
      await until("Mosh foreground terminal", () => read("Boolean(" + field + ")"));
      if (deleted) {
        const prompt = await until("SSH password prompt", async () => {
          if (await read(`Boolean(document.querySelector('input[type="password"]'))`)) return "field";
          if (/password/i.test(await read("document.body.innerText"))) return "terminal";
        });
        if (prompt === "field") await click(win, `document.querySelector('input[type="password"]')`);
        else await read(field + ".focus()");
        const secret = JSON.parse(process.env.NETCATTY_CWD_FIXTURE)[0].password;
        await web.debugger.sendCommand("Input.insertText", {text: secret});
        await enter();
        await until("authenticated Mosh connection", async () => (await model()).statuses.mosh === "connected");
      }
      await sleep(650);
      await read(field + ".focus()");
      await web.debugger.sendCommand("Input.insertText", {text: '{ id -un; tty; echo mosh-output; } >>' + marker});
      await enter();
      const proof = await until("first command reached the real UDP shell", () =>
        containerCommand("sh", "-c", 'test ! -f "$1" || cat "$1"', "marker", marker).trim());
      assert.match(proof, /^moshlab\n\/dev\/pts\/\d+\nmosh-output$/);
      console.log(deleted ? "Deleted Mosh prompted for fresh credentials on its archived endpoint:" :
        "Saved Mosh connected while Vault remained active:", proof);
    } finally {
      win.destroy();
    }
  }
};
