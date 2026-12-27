const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");

function xdo(...args) {
  return execFileSync("xdotool", args.map(String), {
    encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], timeout: 3000,
  }).trim();
}

module.exports = async function verify({main, attach, until, pid, tmp}) {
  await until("Vault mounted", () => main("!!document.querySelector('[data-tab-id=vault]')"));
  await main("window.netcatty.openSettingsWindow()");
  const settings = await attach("#/settings");
  const row = (key) => `document.querySelector('[data-settings-anchor="system-session-logs-${key}"]')`;
  const control = (key) => `${row(key)}?.querySelector('button')`;
  const read = (key) => settings(`localStorage.getItem("netcatty_session_logs_${key}_v1")`);
  const checked = (key) => settings(`${control(key)}?.getAttribute("aria-checked")`);
  const text = (key) => settings(`${row(key)}?.textContent`);
  const system = `[...document.querySelectorAll('[role="tab"]')].find(el => el.innerText.trim() === 'System')`;

  async function click(element) {
    const [x, y] = await until("visible " + element, () => settings(`(() => {
      const el = ${element};
      if (!el) return;
      el.scrollIntoView({block:"center"});
      const r = el.getBoundingClientRect();
      return r.width && r.height && [r.x + r.width/2, r.y + r.height/2];
    })()`));
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
      await settings.send("Input.dispatchMouseEvent", {
        type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: 1,
      });
    }
  }

  await click(system);
  await until("settings loaded", () => text("enable"));
  const measured = {};
  for (const key of ["enable", "directory", "format", "timestamps"]) {
    measured[key] = await settings(`(() => {
      const r = ${control(key)}.getBoundingClientRect();
      return [r.width, r.height];
    })()`);
  }
  console.log("Electron session log control sizes", JSON.stringify(measured));
  assert.equal(await checked("enable"), "false");
  assert.equal(await checked("timestamps"), "false");
  assert.match(await text("format"), /\.txt/);
  assert.match(await text("directory"), /No directory selected/i);
  const clearButton = `${row("timestamps")}.nextElementSibling.querySelector("button")`;
  const clearState = () => settings(`(() => {
    const button = ${clearButton};
    const r = button.getBoundingClientRect();
    return {name: button.textContent.trim(), disabled: button.disabled, size: [r.width, r.height]};
  })()`);
  const unconfigured = await clearState();
  assert.equal(unconfigured.name, "Clear all logs");
  assert.equal(unconfigured.disabled, true);
  console.log("Clear all logs control size", unconfigured.size);
  for (const [anchor, key] of [["enable", "enabled"], ["timestamps", "timestamps_enabled"]]) {
    await click(control(anchor));
    await until(key + " persisted", async () => (await read(key)) === "true");
  }

  for (const [label, key] of [[".log", "raw"], [".html", "html"], [".txt", "txt"]]) {
    await click(control("format"));
    const options = await until("three format options", () => settings(`(() => {
      const rows = [...document.querySelectorAll('[role="option"]')].map(o => o.textContent.trim());
      return rows.length === 3 && rows;
    })()`));
    assert.deepEqual(options.map(o => o.match(/\((\.[a-z]+)\)/)[1]), [".txt", ".log", ".html"]);
    await click(`[...document.querySelectorAll('[role="option"]')].find(o => o.textContent.includes("${label}"))`);
    await until(key + " format persisted", async () => (await read("format")) === key);
  }

  function visibleChooser() {
    try {
      return xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", "^Select Session Logs Directory$").split(/\s+/)[0];
    } catch {
      return undefined;
    }
  }
  await click(control("directory"));
  const cancel = await until("GTK directory chooser", visibleChooser);
  xdo("windowfocus", "--sync", cancel, "key", "Escape");
  await until("GTK chooser closed", () => !visibleChooser());
  assert.equal(await read("dir"), "");
  assert.match(await text("directory"), /No directory selected/i);

  const selected = path.join(tmp, "chosen log folder");
  fs.mkdirSync(selected);
  await click(control("directory"));
  const chooser = await until("new GTK directory chooser", visibleChooser);
  xdo("windowfocus", "--sync", chooser, "key", "ctrl+l");
  await delay(200);
  xdo("type", "--clearmodifiers", "--", selected);
  await delay(300);
  const bounds = Object.fromEntries(xdo("getwindowgeometry", "--shell", chooser).split("\n").map(l => l.split("=")));
  xdo("mousemove", "--window", chooser, Number(bounds.WIDTH) - 65, Number(bounds.HEIGHT) - 25, "click", 1);
  await until("selected path persisted", async () => (await read("dir")) === selected);
  assert.equal(await settings(`${row("directory")}.querySelectorAll("button").length`), 2);
  assert.equal((await clearState()).disabled, false);

  const visibleSettings = () => {
    try {
      return xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", "^netcatty Settings$");
    } catch {
      return undefined;
    }
  };
  assert.ok(visibleSettings());
  await main("window.netcatty.closeSettingsWindow()");
  await until("Settings window closed", () => !visibleSettings());
  await main("window.netcatty.openSettingsWindow()");
  await until("Settings window reopened", visibleSettings);
  await until("reopened System settings", () => text("format"));
  assert.equal(await checked("enable"), "true");
  assert.equal(await checked("timestamps"), "true");
  assert.match(await text("format"), /\.txt/);
  assert.match(await text("directory"), /chosen log folder/);
  console.log("System log controls, all three formats, GTK cancel/select and all four persisted settings passed.");
};
