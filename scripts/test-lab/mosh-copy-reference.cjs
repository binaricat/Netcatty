const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

module.exports = async ({makeWindow, click, until, query, requests, host, getPeer}) => {
  const win = await makeWindow(query);
  const read = expression => win.webContents.executeJavaScript(expression);
  const exec = (...args) => execFileSync("docker", ["exec", process.env.NETCATTY_MOSH_LAB, ...args], {encoding:"utf8"});
  const accepted = () => exec("cat", "/tmp/mosh-ssh.log").split("\n").filter(line => line.includes("Accepted password for moshlab")).length;
  const field = `[...document.querySelectorAll(".xterm-helper-textarea")].find(e=>e.getBoundingClientRect().width>0)`;
  const enter = async web => {
    for (const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent", {
      type, key:"Enter", code:"Enter", windowsVirtualKeyCode:13,
    });
  };
  try {
    await read("window.setup.open()");
    const id = await until("initial Mosh source", async () => {
      const model = await read("window.model");
      return model.sessions[0]?.status === "connected" && model.sessions[0].id;
    });
    // The original saved host also opens a short-lived SSH stats companion.
    await until("original bootstrap and stats companion", () => accepted() === 2);
    await until("remote source login shell", () => exec("sh","-c","test ! -f /tmp/netcatty-mosh-ready || cat /tmp/netcatty-mosh-ready").trim() === "shell-ready");
    await until("initial Mosh interactive prompt", () => read("Boolean("+field+")"));
    await read(field+".focus()");
    await win.webContents.debugger.sendCommand("Input.insertText", {text:"tty >/tmp/mosh-source-pty"});
    await enter(win.webContents);
    const sourceTty = await until("source Mosh PTY", () => exec("sh","-c","test ! -f /tmp/mosh-source-pty || cat /tmp/mosh-source-pty").trim());
    assert.match(sourceTty, /^\/dev\/pts\/\d+$/);
    await read('window.setup.change("deleted")');
    await until("Vault deletion reached original terminal", async () => !(await read("window.model.sessions[0].host")).password);
    const actions = ["Copy Tab", "Duplicate Session", "Copy Tab to New Window"];
    for (const [index, label] of actions.entries()) {
      await read('window.setup.activate('+JSON.stringify(id)+')');
      const count = accepted(), before = requests.length;
      await click(win, 'document.querySelector(\'[data-tab-id="'+id+'"]\')', "right");
      await click(win, `[...document.querySelectorAll('[role="menuitem"]')].find(e=>e.textContent.trim()===${JSON.stringify(label)})`, "left");
      const owner = label === "Copy Tab to New Window" ? await until("peer window", getPeer) : win;
      const web = owner.webContents;
      const child = await until("new Mosh tab", async () => {
        const model = await web.executeJavaScript("window.model");
        return model?.active && model.active !== id && model.sessions.some(s => s.id === model.active) && model.active;
      });
      await until("clone bootstrap without saved password", () =>
        requests.slice(before).some(r => r.sessionId === child && r.hostname === host.hostname && r.port === host.port && !r.password));
      const prompt = await until("copied shell requesting credentials", async () => {
        if (await web.executeJavaScript(`Boolean(document.querySelector('input[type="password"]'))`)) return "field";
        if (/password/i.test(await web.executeJavaScript("document.body.innerText"))) return "terminal";
      });
      assert.equal(accepted(), count);
      if (prompt === "field") await click(owner, `document.querySelector('input[type="password"]')`, "left");
      else await web.executeJavaScript(field+".focus()");
      await web.debugger.sendCommand("Input.insertText", {text:host.password});
      await enter(web);
      await until("user authenticated Mosh clone", async () => (await web.executeJavaScript("window.model.sessions.find(s=>s.id==="+JSON.stringify(child)+")"))?.status === "connected");
      await sleep(550);
      await web.executeJavaScript(field+".focus()");
      const marker = "/tmp/mosh-copy-"+index;
      await web.debugger.sendCommand("Input.insertText", {text:'{ id -un; tty; echo clone; } >>'+marker});
      await enter(web);
      const proof = await until("real copied UDP shell", () => exec("sh","-c",'test ! -f "$1" || cat "$1"', "marker", marker).trim());
      assert.match(proof, /^moshlab\n\/dev\/pts\/\d+\nclone$/);
      const tty = proof.split("\n")[1];
      assert.notEqual(tty, sourceTty);
      console.log(label, "prompted for credentials after Vault deletion and opened", tty, "from", sourceTty);
      if (owner !== win) owner.destroy();
    }
  } finally {
    win.destroy();
  }
};
