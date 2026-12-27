const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const { execFileSync } = require("node:child_process");
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const sha = (text) => crypto.createHash("sha256").update(text).digest("hex");

module.exports = async (main, electron, click, rejectSource, closing, owner) => {
  const { BrowserWindow, clipboard } = electron;
  const container = process.env.NETCATTY_REFERENCE_CONTAINER;
  const path = "/home/nctclone/proof.txt";
  const docker = (...args) => execFileSync("docker", ["exec", container, ...args], { encoding: "utf8" }).trim();
  const hash = () => docker("sha256sum", path).split(" ")[0];
  function writes() {
    const events = [];
    for (const line of docker("cat", "/tmp/netcatty-sftp-requests.log").split("\n")) {
      if (line.includes('open "' + path + '"') && line.includes("WRITE")) events.push("open");
      else if (line.includes('close "' + path + '"')) {
        const written = line.match(/written ([1-9]\d*)/);
        if (written) events.push(Number(written[1]));
      }
    }
    return events;
  }
  const key = (chord) => execFileSync("xdotool", ["key", "--clearmodifiers", chord]);
  let win = main;
  const js = (expr) => win.webContents.executeJavaScript(expr);
  const editor = "window.monaco?.editor.getEditors().find(e=>e.getDomNode()?.getBoundingClientRect().width && getComputedStyle(e.getDomNode()).visibility!=='hidden')";
  const current = () => js(editor + "?.getValue()");
  const readOnly = () => js("(()=>{const e=" + editor + ";return e && [e.getOption(monaco.editor.EditorOption.readOnly),e.getOption(monaco.editor.EditorOption.domReadOnly)]})()");
  function reads() {
    return docker("cat", "/tmp/netcatty-sftp-requests.log").split("\n")
      .filter((line) => line.includes('open "' + path + '"') && line.includes("flags READ")).length;
  }
  async function wait(description, probe) {
    for (const end = Date.now() + 12000; Date.now() < end; ) {
      if (await probe()) return;
      await pause(60);
    }
    throw new Error("Timeout waiting for " + description);
  }
  function pointer(x, y, button = "left") {
    for (const type of ["mouseMove", "mouseDown", "mouseUp"])
      win.webContents.sendInputEvent({ type, x, y, button, clickCount: 1 });
  }
  async function clickNode(expr, button) {
    const [x, y] = await js("(()=>{const r=(" + expr + ").getBoundingClientRect();return [Math.round(r.x+r.width/2), Math.round(r.y+r.height/2)]})()")
      .catch((error) => {throw new Error("Cannot click " + expr + ": " + error.message);});
    pointer(x, y, button);
  }
  const control = (selector) => "document.querySelector(" + JSON.stringify(selector) + ").closest('button')";
  async function focus() {
    win.focus();
    execFileSync("xdotool", ["windowfocus", "--sync", String(win.getNativeWindowHandle().readUInt32LE())]);
    await js(editor + ".focus()");
    await wait("visible document focus", () => js(editor + ".hasTextFocus()"));
  }
  async function replace(value) {
    await focus();
    const original = await current();
    key("ctrl+a");
    await wait("whole document selected", () => js("(()=>{const e=" + editor +
      ";return e.getModel().getValueInRange(e.getSelection())===" + JSON.stringify(original) + "})()"));
    await win.webContents.insertText(value);
    await wait("visible draft", async () => await current() === value);
  }
  const controls = {
    main, BrowserWindow, click, selectWindow: (next) => {
      win=next;
      win.focus();
      execFileSync("xdotool", ["windowraise", String(win.getNativeWindowHandle().readUInt32LE()),
        "windowfocus", "--sync", String(win.getNativeWindowHandle().readUInt32LE())]);
    }, js, current, clickNode,
    control, wait, replace, key, docker,
  };
  if (owner) return require("./sftp-editor-owner-reference.cjs")(controls, owner);
  if (closing) return require("./sftp-editor-closing-reference.cjs")(controls, closing);
  await click("edit-file");
  let previous = "ORIGINAL\n";
  for (const place of ["modal", "tab", "window"]) {
    const draft = "blocked-" + place;
    const newer = draft + "-new-window";
    const before = BrowserWindow.getAllWindows().length;
    await wait("Monaco loaded current remote contents", async () => await current() === previous);
    await replace(draft);
    const priorEvents = writes().length;
    const priorReads = reads();
    const pids = docker("ps", "-C", "sftp-server", "-o", "pid=").split(/\s+/);
    assert.ok(pids.length && pids.every((pid) => /^\d+$/.test(pid)));
    docker("kill", "-STOP", ...pids);
    try {
      assert.ok(pids.every((pid) => docker("ps", "-p", pid, "-o", "stat=").startsWith("T")));
      key("ctrl+s");
      await wait("readOnly and domReadOnly", async () => (await readOnly())?.every(Boolean));
      await focus(); key("End");
      execFileSync("xdotool", ["type", "--clearmodifiers", "INVALID_TYPE"]);
      clipboard.writeText("INVALID_PASTE"); key("ctrl+v"); key("ctrl+s");
      const transfers = place === "modal" ? [".lucide-maximize-2", ".lucide-square-arrow-out-up-right"]
        : place === "tab" ? [".lucide-square-arrow-out-up-right"] : [".lucide-panel-left"];
      for (const selector of transfers) {
        assert.equal(await js(control(selector) + ".disabled"), true);
        await clickNode(control(selector));
      }
      assert.equal(BrowserWindow.getAllWindows().length, before);
      assert.equal(await current(), draft);
      assert.equal(hash(), sha(previous));
      if (place === "tab") {
        // Reserve a visible tab-strip slot in the small renderer fixture. The component
        // and its context menu are the release EditorTopTab and Radix implementation.
        await js("document.body.classList.add('test-show-tab')");
        await clickNode("document.querySelector('[data-tab-type=editor]')", "right");
        await wait("actual editor tab context menu", () => js("Boolean(document.querySelector('[role=menuitem]'))"));
        await clickNode("document.querySelector('[role=menuitem] .lucide-square-arrow-out-up-right').closest('[role=menuitem]')");
        await wait("second BrowserWindow while original SFTP write is pending",
          () => BrowserWindow.getAllWindows().some((w) => w !== main && w.isVisible()));
        win = BrowserWindow.getAllWindows().find((w) => w !== main);
        await wait("installed draft in new editor", async () => await current() === draft);
        assert.ok((await readOnly()).every((v) => !v));
        await replace(newer);
        assert.equal(hash(), sha(previous));
        if (rejectSource) docker("chmod", "0444", path);
        key("ctrl+s");
        await wait("the detached save is pending", async () => (await readOnly())?.every(Boolean));
        assert.equal(writes().length, priorEvents);
      }
    } finally {
      docker("kill", "-CONT", ...pids);
    }
    if (place === "tab") {
      if (rejectSource) {
        await wait("the server rejected the original write", () =>
          /Permission denied/i.test(docker("cat", "/tmp/netcatty-sftp-requests.log")));
        assert.equal(hash(), sha(previous));
        await wait("failed write unlocked the detached draft", async () => (await readOnly())?.every((v) => !v));
        assert.equal(writes().slice(priorEvents).length, 1);
        assert.equal(await current(), newer);
        assert.equal(win.getTitle(), "* proof.txt");
        win.close();
        await wait("dirty window asks before closing", () => js("Boolean(document.querySelector('[role=dialog]'))"));
        await clickNode("Array.from(document.querySelectorAll('[role=dialog] button')).find(b=>b.textContent.trim()==='Cancel')");
        await wait("cancelled close left draft visible", async () => await current() === newer
          && !(await js("Boolean(document.querySelector('[role=dialog]'))")));
        docker("chmod", "0644", path);
        await focus(); key("ctrl+s");
      } else {
        await wait("original and detached writes completed in serial order", () => {
          const expected = ["open", Buffer.byteLength(draft), "open", Buffer.byteLength(newer)];
          return JSON.stringify(writes().slice(priorEvents)) === JSON.stringify(expected);
        });
      }
      await wait("detached draft reached the server", () => hash() === sha(newer));
      await wait("detached save cleared dirty title", () => win.getTitle() === "proof.txt");
      previous = newer;
    } else {
      await wait("held draft reached the server", () => hash() === sha(draft));
      await wait("edit unlocked after acknowledgement", async () => (await readOnly())?.every((v) => !v));
      previous = draft;
      if (place === "modal") {
        await clickNode(control(".lucide-maximize-2"));
        await wait("promoted to editor tab", () => js("!document.querySelector('[role=dialog]')"));
      } else {
        await wait("clean detached title", () => win.getTitle() === "proof.txt");
        win.close();
        await wait("closed clean editor window", () => BrowserWindow.getAllWindows().every((w) => w === main));
      }
    }
    assert.equal(reads(), priorReads, "transferring the open document must retain the existing draft without another SFTP read");
    console.log(place, rejectSource ? "source permission-denied case" : "source success case",
      "whole document, actual SFTP and window placement verified", hash());
  }
  main.destroy();
};
