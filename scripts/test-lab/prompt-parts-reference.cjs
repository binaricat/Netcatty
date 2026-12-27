// Exercise the production Terminal component through Electron input and inspect live xterm rows.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

module.exports = async ({ web, until, read, dir, remote }) => {
  const root = remote ? "/tmp/prompt-parts" : dir;
  const prompt = "user@split:/fixture$";
  const guard = path.join(root, "release");
  function gate(open) {
    if (remote) {
      const command = open ? ["touch", guard] : ["rm", "-f", guard];
      execFileSync("docker", ["exec", remote.container, ...command]);
    } else if (open) {
      fs.writeFileSync(guard, "");
    } else {
      fs.rmSync(guard, { force: true });
    }
  }
  function serverInterval() {
    const file = path.join(root, "write-interval");
    return Number(remote
      ? execFileSync("docker", ["exec", remote.container, "cat", file], { encoding: "utf8" })
      : fs.readFileSync(file, "utf8"));
  }
  const lines = () => read(`(() => {
    const b = window.activeXTerm?.buffer.active;
    if (!b) return [];
    return Array.from({length: b.baseY + b.cursorY + 1}, (_, i) => b.getLine(i).translateToString(true));
  })()`);
  async function type(text, enter = true) {
    await read("window.activeXTerm.focus()");
    if (text) await web.debugger.sendCommand("Input.insertText", { text });
    if (enter) {
      for (const type of ["keyDown", "keyUp"]) {
        await web.debugger.sendCommand("Input.dispatchKeyEvent", {
          type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13,
        });
      }
    }
  }
  await until("real Bash prompt", async () =>
    (await lines()).some(line => line.trim().endsWith("$") || line.trim().endsWith("#")));
  await type("source '" + root + "/prompt-parts.bash'");
  await until("full source prompt", async () => (await lines()).at(-1) === prompt);
  const cases = [
    ["gate", false], ["gate", true], ["early", false], ["fast", false],
    ["fast", true], ["brief", false], ["slow", false],
  ];
  for (const [mode, newline] of cases) {
    const tag = mode + (newline ? "-nl" : "-tail");
    const ack = "ACK-" + tag;
    gate(false);
    await type("prompt_fixture_mode=" + mode + "; printf '" + tag + (newline ? "\\n" : "") + "'");
    let midway;
    if (mode === "gate" || mode === "early") {
      midway = await until("partial " + tag, async () => {
        const rows = await lines();
        return rows.at(-1)?.endsWith("user@sp") && rows.slice(-2);
      });
      assert.equal(midway.at(-1), newline ? "user@sp" : tag + "user@sp");
      if (mode === "early") await type("echo " + ack, false);
      gate(true);
    }
    const rows = await until("completed " + tag, async () => {
      const rows = (await lines()).slice(-3);
      return rows.at(-1)?.includes("lit:/fixture$") && rows.some(line => line.includes(tag))
        && (mode === "early" || rows.at(-1)?.endsWith(prompt)) && rows;
    });
    let elapsedUs;
    if (mode === "brief" || mode === "slow") {
      elapsedUs = serverInterval();
      assert.ok(mode === "brief" ? elapsedUs >= 4000 && elapsedUs < 16000 : elapsedUs >= 120000,
        "server write interval in µs: " + elapsedUs);
    }
    if (newline || mode === "fast" || mode === "brief") assert.deepEqual(rows.slice(-2), [tag, prompt]);
    if ((mode === "gate" || mode === "slow") && !newline) assert.equal(rows.at(-1), tag + prompt);
    await type(mode === "early" ? "" : "echo " + ack);
    await until("ack " + tag, async () => {
      const rows = await lines();
      return rows.at(-2) === ack && rows.at(-1) === prompt;
    });
    console.log(JSON.stringify({
      transport: remote ? "ssh" : "local", tag, midway, rows, input: ack, write_interval_us: elapsedUs,
    }));
  }
};
