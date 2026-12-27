const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const xdo = (...args) => execFileSync("xdotool", args.map(String), {
  encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], timeout: 4000,
}).trim();

module.exports = async function verify({main, attach, until, pid, tmp, directory, first, manual, mark}) {
  const timestamp = "2026-11-28T01-02-03";
  const artifact = timestamp + ".TXT";
  const external = path.join(tmp, "outside-log-root");
  fs.mkdirSync(external);
  fs.writeFileSync(path.join(external, artifact), "outside");
  const abs = name => path.join(directory, name);
  const write = (name, data = name) => {
    fs.mkdirSync(path.dirname(abs(name)), {recursive:true});
    fs.writeFileSync(abs(name), data);
  };
  const inactive = [
    artifact, "prefix_" + timestamp + ".HtMl", "9999-45-67T89-90-91.log",
    "old-host/" + artifact, "old-host/another_" + timestamp + ".log",
    "mixed/" + artifact, "mixed/labeled_" + timestamp + ".html",
    path.relative(directory, path.join(path.dirname(first), "inactive_" + timestamp + ".txt")),
  ];
  const unrelated = ["keep.txt", timestamp + ".ans", "_" + timestamp + ".txt",
    "sub/deeper/" + artifact, "mixed/foreign", "no-delete/" + artifact, "no-delete/foreign"];
  for (const name of [...inactive, ...unrelated]) write(name);
  for (const name of ["empty", "unreadable"]) fs.mkdirSync(abs(name));
  fs.symlinkSync(external, abs("linked-host"), "dir");
  fs.symlinkSync(path.join(external, artifact), abs("link_" + timestamp + ".txt"));
  fs.symlinkSync(path.join(external, artifact), abs("mixed/link_" + timestamp + ".txt"));
  const permissionChecks = process.getuid() !== 0;
  if (permissionChecks) {
    fs.chmodSync(abs("no-delete"), 0o555);
    fs.chmodSync(abs("unreadable"), 0);
  }

  try {
    await main("window.netcatty.openSettingsWindow()");
    const settings = await attach("#/settings");
    async function click(el, pending = false) {
      const [x, y] = await until("clickable " + el, () => settings(`(() => {
        const item = ${el}; if (!item || item.disabled) return;
        item.scrollIntoView({block:"center"});
        const r = item.getBoundingClientRect();
        const x = r.x + r.width/2, y = r.y + r.height/2;
        if (item.contains(document.elementFromPoint(x,y))) return [x,y];
      })()`));
      await settings.send("Input.dispatchMouseEvent", {type:"mousePressed", x, y, button:"left", clickCount:1});
      const released = settings.send("Input.dispatchMouseEvent", {type:"mouseReleased", x, y, button:"left", clickCount:1});
      if (!pending) await released;
      return {released};
    }
    await click("[...document.querySelectorAll('[role=tab]')].find(n => n.textContent.trim() === 'System')");
    const clear = "document.querySelector('[data-settings-anchor=system-session-logs-timestamps]')?.nextElementSibling?.querySelector('button')";
    await until("system settings loaded", () => settings("!!document.querySelector('[data-settings-anchor=system-session-logs-enable]')"));
    const identify = () => xdo("search", "--onlyvisible", "--name", ".*").split(/\s+/);
    async function decide(accept) {
      const before = new Set(identify());
      const {released} = await click(clear, true);
      const dialog = await until("OS confirmation dialog", () => identify().find(w => !before.has(w)));
      console.log("Confirmation window", xdo("getwindowname", dialog));
      xdo("windowfocus", "--sync", dialog, "key", accept ? "Return" : "Escape");
      await released;
      await until("confirmation dismissed", () => !identify().includes(dialog));
    }
    const result = () => settings("document.body.innerText.match(/Deleted [0-9]+ file\\(s\\), [0-9]+ failed\\./)?.[0]");
    await decide(false);
    assert.equal(await result(), undefined);
    for (const name of inactive) assert(fs.existsSync(abs(name)), name);
    await decide(true);
    const expected = permissionChecks ? "Deleted 7 file(s), 2 failed." : "Deleted 8 file(s), 0 failed.";
    await until(expected, async () => (await result()) === expected);
    for (const name of inactive) assert(!fs.existsSync(abs(name)), name);
    assert(!fs.existsSync(abs("old-host")));
    for (const name of unrelated) {
      if (permissionChecks || name !== "no-delete/" + artifact) assert.equal(fs.readFileSync(abs(name), "utf8"), name);
    }
    for (const name of ["linked-host", "link_" + timestamp + ".txt", "mixed/link_" + timestamp + ".txt"])
      assert(fs.lstatSync(abs(name)).isSymbolicLink(), name);
    assert.equal(fs.readFileSync(path.join(external, artifact), "utf8"), "outside");
    assert(fs.existsSync(abs("empty")) && fs.existsSync(abs("unreadable")));
    await decide(false);
    assert.equal(await result(), expected);
    await main("window.netcatty.closeSettingsWindow()");
    await mark("after-clear", first, manual);
    console.log("Clear-all cancelled and confirmed;", expected, "Both live files contain subsequent shell output.");
  } finally {
    if (permissionChecks) for (const name of ["no-delete", "unreadable"]) fs.chmodSync(abs(name), 0o755);
  }
};
