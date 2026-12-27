const fs = require("node:fs"),
  path = require("node:path"),
  assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
exports.test = async ({ makeWindow, click, until, dialIds }) => {
  const cid = process.env.NETCATTY_ET_LAB,
    dir = process.env.NETCATTY_ET_DIR;
  const marker = (name) =>
    execFileSync("docker", ["exec", cid, "sh", "-c", 'test ! -e "$1" || cat "$1"', "_", name], {
      encoding: "utf8",
    }).trim();
  const ssh = () => marker("/tmp/et-sshd");
  const count = (route = "primary") => {
    try {
      return Number(fs.readFileSync(path.join(dir, route + ".count"), "utf8"));
    } catch {
      return 0;
    }
  };
  const orphan = process.env.NETCATTY_ET_DELETED === "1";
  for (const enabled of orphan ? [true] : [false, true]) {
    const win = await makeWindow(orphan ? "deleted=1" : enabled ? "enabled=1" : "off=1"),
      web = win.webContents;
    const button = (name) =>
      click(win, `[...document.querySelectorAll("button")].find(e=>e.textContent===${JSON.stringify(name)})`);
    const model = () => web.executeJavaScript("window.cold()");
    try {
      await sleep(650);
      assert.deepEqual(dialIds, []);
      assert.equal(count(), 0);
      assert.ok(!ssh().includes("Connection from"));
      await button("Hydrate");
      if (!enabled) {
        await sleep(700);
        assert.deepEqual(dialIds, []);
        assert.equal(count(), 0);
        assert.ok(!ssh().includes("Connection from"));
        continue;
      }
      await until("restored ET backend from Vault", () => dialIds.includes("etcase"));
      if (orphan) {
        await until("orphaned ET contacted default port 2022", () => count("default") > 0);
      } else {
        await until("real ET shell", () => marker("/tmp/et-shell-ready"));
        assert.ok(count() >= 1);
      }
      assert.equal((await model()).active, "vault");
      await button("ET");
      const field = `document.querySelector('[data-session-id="etcase"]:not([inert]) .xterm-helper-textarea')`;
      const send = async (target, text) => {
        await web.executeJavaScript(target + ".focus()");
        await web.debugger.sendCommand("Input.insertText", { text });
        for (const type of ["keyDown", "keyUp"])
          await web.debugger.sendCommand("Input.dispatchKeyEvent", {
            type,
            key: "Enter",
            code: "Enter",
            windowsVirtualKeyCode: 13,
          });
      };
      const submit = async (label) => {
        await until("ET active textarea", () => web.executeJavaScript("Boolean(" + field + ")"));
        const file = "/tmp/netcatty-et-" + label;
        await send(field, `{ echo $$; tty; id -un; echo ${label}; } >>${file}`);
        const proof = (
          await until(label + " remote proof", () => {
            const text = marker(file);
            return text.endsWith("\n" + label) && text;
          })
        ).split("\n");
        assert.equal(proof.length, 4);
        assert.equal(proof[2], "etlab");
        assert.equal(proof[3], label);
        return proof.slice(0, 2);
      };
      if (orphan) {
        const password = "document.querySelector('input[type=password]')";
        const prompt = await until("password request for the deleted ET host", async () => {
          if (await web.executeJavaScript("Boolean(" + password + ")")) return password;
          if (/password/i.test(await web.executeJavaScript("document.body.innerText"))) return field;
        });
        assert.ok(!ssh().includes("Accepted password") && !marker("/tmp/et-shell-ready"));
        await send(prompt, JSON.parse(process.env.NETCATTY_CWD_FIXTURE)[0].password);
        await until("actual orphaned ET shell", () => marker("/tmp/et-shell-ready"));
        const proof = await submit("orphaned");
        assert.ok(proof[1].startsWith("/dev/pts/"));
        assert.equal(count(), 0);
        assert.equal(count("different-ssh"), 0);
        console.log(
          "Electron cold orphan prompted once and reached the archived SSH port and default ET 2022",
          proof,
        );
        continue;
      }
      const first = await submit("before");
      await until(
        "bootstrap and companion SSH login",
        () =>
          ssh()
            .split("\n")
            .filter((x) => x.includes("Accepted password")).length === 2,
      );
      const initial = count(),
        auth = ssh()
          .split("\n")
          .filter((x) => x.includes("Accepted password")).length;
      fs.writeFileSync(path.join(dir, "primary.drop"), "drop");
      await until("ET reconnected over new TCP", () => count() > initial);
      const next = await submit("after");
      assert.deepEqual(first, next);
      assert.equal(
        ssh()
          .split("\n")
          .filter((x) => x.includes("Accepted password")).length,
        auth,
      );
      console.log(
        "Electron restored ET in background, then resumed same shell after TCP drop",
        first,
        next,
        "connections",
        initial,
        count(),
      );
    } catch (error) {
      console.error("ET result before failure", await model(), dialIds, count());
      throw error;
    } finally {
      win.destroy();
    }
  }
};
