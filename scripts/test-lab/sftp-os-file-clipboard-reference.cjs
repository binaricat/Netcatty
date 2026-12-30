// Run under xvfb-run with the reference checkout's Electron executable.
const { app, BrowserWindow, clipboard } = require("electron");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");
const { spawnSync, spawn } = require("node:child_process");
const reference = path.resolve(process.argv.at(-1));
const { readClipboardFiles } = require(path.join(reference, "electron/bridges/clipboardFiles.cjs"));

app.whenReady().then(async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-clipboard-reference-"));
  let owner;
  try {
    const source = path.join(root, "clipboard document.txt");
    fs.writeFileSync(source, "clipboard workflow\n");
    const win = new BrowserWindow({ width: 640, height: 480 });
    const page = path.join(root, "clipboard.html");
    fs.writeFileSync(page, '<textarea autofocus></textarea>');
    await win.loadFile(page);
    win.webContents.session.setPermissionRequestHandler((_contents, permission, respond) =>
      respond(permission === "clipboard-read"));
    await win.webContents.executeJavaScript(`window.received = null;
      document.querySelector("textarea").focus();
      document.addEventListener("paste", e => {
        const files = Array.from(e.clipboardData.items).map(item => item.getAsFile()).filter(Boolean);
        window.received = {files: files.map(file => file.name), text: e.clipboardData.getData("text/plain")};
      });`);
    const payload = pathToFileURL(source).href + "\r\n";
    const formats = process.env.NETCATTY_FILE_FORMATS || "files";
    const hasFiles = formats.split("+").includes("files");
    if (formats === "files") {
      const put = spawnSync("xclip", ["-selection", "clipboard", "-target", "text/uri-list", "-in"],
        { input: payload, stdio: ["pipe", "ignore", "ignore"] });
      assert.equal(put.status, 0);
    } else {
      owner = spawn("/usr/bin/python3", [path.join(__dirname, "file-clipboard-owner.py"), source, formats],
        {stdio: ["ignore", "pipe", "inherit"]});
      await new Promise((resolve, reject) => {
        owner.stdout.once("data", bytes => String(bytes).trim() === "READY" ? resolve() : reject(Error("No clipboard owner")));
        owner.once("error", reject);
        owner.once("exit", code => reject(Error("Clipboard owner exited " + code)));
      });
    }
    const result = await readClipboardFiles({ clipboard, fsImpl: fs, pathImpl: path });
    assert.equal(result.length, hasFiles ? 1 : 0);
    if (hasFiles) assert.equal(result[0].path, source);
    console.log("Electron read the file manager URI and resolved the original local path.");
    win.focus();
    if (formats.includes("text")) {
      const text = await win.webContents.executeJavaScript("navigator.clipboard.readText()", true);
      assert.equal(text, "ordinary clipboard text");
      console.log("Renderer clipboard text", formats, JSON.stringify(text));
    }
    win.webContents.paste();
    for (let i = 0; i < 50; i++) {
      const seen = await win.webContents.executeJavaScript("window.received");
      if (seen !== null) {
        const expected = hasFiles ? [path.basename(source)] : formats.includes("image") ? ["image.png"] : [];
        assert.deepEqual(seen.files, expected);
        assert.equal(seen.text, !hasFiles && formats.includes("text") ? "ordinary clipboard text" : "");
        console.log(formats, JSON.stringify(seen));
        console.log("Chromium paste exposes the selected file to the Catty getAsFile handler.");
        break;
      }
      if (i === 49) throw Error("No ClipboardEvent from Electron paste");
      await new Promise(resolve => setTimeout(resolve, 40));
    }
    win.destroy();
  } finally {
    owner?.kill();
    fs.rmSync(root, { recursive: true, force: true });
  }
}).then(() => app.exit(0), error => { console.error(error); app.exit(1); });
