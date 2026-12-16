"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { mkdirSync, mkdtempSync, readFileSync, writeFileSync, readdirSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const path = require("node:path");
const { getFreshIdlePrompt, getVisibleIdlePrompt, trackSessionIdlePrompt } = require("../ai/shellUtils.cjs");
const { buildShellIntegrationCommand } = require("./shellIntegration.cjs");

function exercisePty(pty, binary, home, env) {
  const terminal = pty.spawn(binary, ["-c", buildShellIntegrationCommand()], {
    cwd: home, cols: 100, rows: 24, name: "xterm-256color",
    env: { HOME: home, TMPDIR: home, SHELL: binary, PATH: process.env.PATH, LANG: "en_US.UTF-8", ...env },
  });
  return new Promise((resolve, reject) => {
    const session = {};
    let output = "";
    let sent = false;
    let finished = false;
    const timer = setTimeout(() => {
      reject(new Error("Shell integration timed out: " + JSON.stringify(output.slice(-800))));
      terminal.kill();
    }, 6000);
    terminal.onData(chunk => {
      if (finished) return;
      output += chunk;
      trackSessionIdlePrompt(session, chunk);
      // Respond to fish's initial terminal capability query.
      if (chunk.includes("\x1b[0c")) terminal.write("\x1b[?1;2c");
      if (sent && !output.includes("result-ok\r\n")) return;
      if ((getFreshIdlePrompt(session) || getVisibleIdlePrompt(session)) !== "custom λ ") return;
      if (!sent) {
        sent = true;
        terminal.write("echo result'-ok'\r");
      } else {
        finished = true;
        terminal.kill();
      }
    });
    terminal.onExit(() => {
      clearTimeout(timer);
      // Wait for the shell to finish writing history before removing HOME.
      if (finished) return resolve(output);
      reject(new Error("Shell exited before returning to an idle prompt: " + JSON.stringify(output.slice(-800))));
    });
  });
}

for (const [shell, profile, config, extra] of [
  ["zsh", ".zshrc", "PROMPT=$'custom header\\ncustom λ '\n"],
  ["zsh", ".zshrc", [
    "autoload -Uz add-zle-hook-widget",
    "user_line_init() { printf '\\033]0;user-line-init\\a' }",
    "add-zle-hook-widget line-init user_line_init",
    "render_prompt() { PROMPT=$'custom header\\ncustom λ ' }",
    "precmd_functions+=(render_prompt)",
    "",
  ].join("\n"), "dynamic precmd prompt"],
  ["zsh", "other dir/.zshrc", "PROMPT='custom λ '\n", "ZDOTDIR"],
  ["bash", ".bash_profile", "PS1='custom λ '\n"],
  ["fish", ".config/fish/config.fish", "function fish_prompt; printf 'custom λ '; end\n"],
  ["fish", ".config/fish/config.fish", "function fish_prompt; printf 'custom λ '; end\n", "no-mark-prompt"],
]) {
  test("session-only SSH integration for " + shell + (extra ? " with " + extra : ""), async (t) => {
    if (process.platform === "win32") return t.skip("requires POSIX PTY");
    const binary = spawnSync("sh", ["-c", "command -v " + shell], { encoding: "utf8" }).stdout?.trim();
    if (!binary) return t.skip(shell + " unavailable");
    let pty;
    try { pty = require("node-pty"); } catch { return t.skip("node-pty unavailable"); }
    const home = mkdtempSync(path.join(tmpdir(), "nc-shell-"));
    t.after(() => rmSync(home, { recursive: true, force: true }));
    const file = path.join(home, profile);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, config);
    const env = extra === "ZDOTDIR" ? { ZDOTDIR: path.dirname(file) }
      : extra === "no-mark-prompt" ? { fish_features: extra } : {};
    const output = await exercisePty(pty, binary, home, env);
    assert.equal(readFileSync(file, "utf8"), config);
    assert.ok(!readdirSync(home).some(name => name.startsWith("netcatty-")));
    assert.equal(output.match(/\x1b\]133;B/g)?.length, 2, JSON.stringify(output));
    if (extra === "dynamic precmd prompt") {
      assert.match(output, /user-line-init\x07\x1b\]133;B/);
      assert.deepEqual(Array.from(output.matchAll(/\x1b\]133;([ABCD])/g), m => m[1]),
        ["D", "A", "B", "C", "D", "A", "B"]);
    }
    assert.match(output, /\x1b\]133;D/);
    // PS0 is only expanded by Bash 4.4 and newer.
    if (shell !== "bash") assert.match(output, /\x1b\]133;C/);
  });
}
