const fs = require("node:fs"),
  path = require("node:path"),
  assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const delay = (ms) => new Promise((r) => setTimeout(r, ms));
module.exports = async ({ makeWindow, click, until, query, requests, host }) => {
  const win = await makeWindow(query),
    web = win.webContents;
  const read = (e) => web.executeJavaScript(e);
  const cid = process.env.NETCATTY_ET_LAB,
    dir = process.env.NETCATTY_ET_DIR;
  const mark = (f) =>
    execFileSync("docker", ["exec", cid, "sh", "-c", 'test ! -e "$1" || cat "$1"', "_", f], {
      encoding: "utf8",
    }).trim();
  const count = (n) => {
    try {
      return Number(fs.readFileSync(path.join(dir, n + ".count"), "utf8"));
    } catch {
      return 0;
    }
  };
  const accepts = () =>
    mark("/tmp/et-sshd")
      .split("\n")
      .filter((l) => l.includes("Accepted password")).length;
  const field = `[...document.querySelectorAll(".xterm-helper-textarea")].find(e=>e.getBoundingClientRect().width)`;
  const enter = async () => {
    for (const type of ["keyDown", "keyUp"])
      await web.debugger.sendCommand("Input.dispatchKeyEvent", {
        type,
        key: "Enter",
        code: "Enter",
        windowsVirtualKeyCode: 13,
      });
  };
  const type = async (text) => {
    await read(field + ".focus()");
    await web.debugger.sendCommand("Input.insertText", { text });
    await enter();
  };
  const report = async (label) => {
    const target = "/tmp/et-copy-" + label;
    await type("{ echo $$; tty; id -un; echo " + label + "; } >>" + target);
    const proof = (
      await until("real " + label + " ET shell", () => {
        const text = mark(target);
        return text.endsWith("\n" + label) && text;
      })
    ).split("\n");
    assert.equal(proof.length, 4);
    assert.deepEqual(proof.slice(2), ["etlab", label]);
    return proof.slice(0, 2);
  };
  try {
    const id = await read("window.setup.open()");
    await until("saved ET shell", () => mark("/tmp/et-shell-ready"));
    await until("initial ssh bootstrap and stats", () => accepts() === 2);
    const source = await report("source");
    const observed = [source];
    assert.ok(count("primary") >= 1);
    for (const mode of ["et-edited", "deleted"]) {
      await read("window.setup.activate(" + JSON.stringify(id) + ")");
      await read("window.setup.change(" + JSON.stringify(mode) + ")");
      const expected = mode === "deleted" ? "default" : "edited",
        old = [count("primary"), count("different-ssh")],
        accepted = accepts(),
        before = requests.length;
      const previousShell = mark("/tmp/et-shell-ready");
      await click(win, "document.querySelector('[data-tab-id=\"" + id + "\"]')", "right");
      await click(
        win,
        `[...document.querySelectorAll('[role=menuitem]')].find(e=>e.textContent.trim()==="Copy Tab")`,
        "left",
      );
      const child = await until("child ET terminal", async () => {
        const m = await read("window.model");
        return m.active !== id && m.sessions.some((s) => s.id === m.active) && m.active;
      });
      const req = await until("requested ET bootstrap", () =>
        requests.slice(before).find((r) => r.sessionId === child && r.hostname),
      );
      assert.equal(req.port, host.port);
      assert.equal(Boolean(req.password), mode !== "deleted");
      assert.equal(
        req.etPort,
        mode === "deleted"
          ? undefined
          : JSON.parse(fs.readFileSync(path.join(dir, "ports.json"), "utf8")).second,
      );
      await until("expected ET endpoint", () => count(expected) > 0);
      assert.deepEqual([count("primary"), count("different-ssh")], old);
      if (mode === "deleted") {
        console.log(
          "Deleted ET vault: no saved password and no dedicated port in start request; saw default 2022; bootstrap SSH kept original port",
          req.port,
        );
        await delay(350);
        assert.equal(accepts(), accepted);
        const prompt = await until("pending password", async () => {
          if (await read(`Boolean(document.querySelector('input[type=password]'))`)) return "field";
          if (/password/i.test(await read("document.body.innerText"))) return "terminal";
        });
        if (prompt === "field") {
          await click(win, `document.querySelector('input[type=password]')`, "left");
          await web.debugger.sendCommand("Input.insertText", { text: host.password });
          await enter();
        } else await type(host.password);
      }
      await until("actual new remote shell", () => {
        const p = mark("/tmp/et-shell-ready");
        return p && p !== previousShell;
      });
      if (mode === "et-edited")
        await until("edited clone bootstrap and companion SSH authentication", () => accepts() === accepted + 2);
      await delay(400);
      const childProof = await report(mode);
      assert.ok(observed.every(([pid, tty]) => pid !== childProof[0] && tty !== childProof[1]));
      observed.push(childProof);
      console.log(mode, "actual ET copy reached", expected, source, childProof);
    }
  } catch (e) {
    console.error(
      "ET clone endpoint counts",
      [count("primary"), count("edited"), count("default"), count("different-ssh")],
      "accepted",
      accepts(),
      "request data",
      requests.map((r) => [r.sessionId, r.port, r.etPort, Boolean(r.password)]),
    );
    throw e;
  } finally {
    win.destroy();
  }
};
