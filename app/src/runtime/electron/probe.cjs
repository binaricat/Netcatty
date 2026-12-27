// Test harness only. Open the disposable profile produced by the native test.
const { app, protocol, BrowserWindow } = require("electron");
const assert = require("node:assert/strict");
const { realpathSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { dirname } = require("node:path");

const profile = realpathSync(process.argv[2]);
assert.equal(dirname(profile), realpathSync(tmpdir()));
app.setPath("userData", profile);
app.setPath("sessionData", profile);
protocol.registerSchemesAsPrivileged([
  { scheme: "app", privileges: { standard: true, secure: true, supportFetchAPI: true } },
]);

app.whenReady().then(async () => {
  protocol.handle("app", () => new Response("<body>Probe</body>", {
    headers: { "Content-Type": "text/html" },
  }));
  const win = new BrowserWindow({
    show: false,
    webPreferences: { sandbox: true, nodeIntegration: false, contextIsolation: true },
  });
  await win.loadURL("app://netcatty/index.html");
  const saved = await win.webContents.executeJavaScript(`({
    hosts: JSON.parse(localStorage.getItem("netcatty_hosts_v1")),
    groups: JSON.parse(localStorage.getItem("netcatty_groups_v1")),
    theme: localStorage.getItem("netcatty_theme_v1"),
    language: localStorage.getItem("netcatty_ui_language_v1"),
  })`);
  assert.equal(saved.hosts.length, 1);
  assert.equal(saved.hosts[0].label, "新版测试机");
  assert.equal(saved.hosts[0].extraFixture, "future-field");
  assert.deepEqual(saved.groups, ["旧版分组"]);
  assert.equal(saved.theme, "dark");
  assert.equal(saved.language, "zh-CN");

  await win.webContents.executeJavaScript(`{
    const hosts = JSON.parse(localStorage.getItem("netcatty_hosts_v1"));
    hosts[0].label = "再次改名测试";
    localStorage.setItem("netcatty_hosts_v1", JSON.stringify(hosts));
  }`);
  win.webContents.session.flushStorageData();
  app.quit();
}).catch(error => {
  console.error(error.message);
  app.exit(1);
});
