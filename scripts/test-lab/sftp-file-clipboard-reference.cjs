const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const {createHash, randomBytes} = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {pathToFileURL} = require("node:url");

module.exports = async ({spec, main, until, press, text, xdo, xid, exec, pane}) => {
  const surface = process.env.NETCATTY_SFTP_FILE_CLIPBOARD;
  assert(["dual", "sidebar"].includes(surface));
  const source = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-clipboard-"));
  const file = "part #一.bin", folder = "input folder", child = "nested file.bin";
  const remoteRoot = "/home/nctclone", targetFolder = "clipboard-selected";
  const docker = (...args) => exec("docker", ["exec", spec.container, ...args]);
  const q = selector => "document.querySelector(" + JSON.stringify(selector) + ")";
  const card = q("[data-host-id=tools-ssh]");
  const dialog = q("[role=dialog]");
  async function doubleClick(element) {
    const point = await until("visible "+element, () => main(
      "(()=>{const r=(" + element + ")?.getBoundingClientRect();return r?.width&&[Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()"
    ));
    xdo("mousemove", "--window", xid, ...point, "click", "--repeat", "2", "--delay", "60", "1");
  }
  function offerClipboard(paths) {
    const data = paths.map(value => pathToFileURL(value).href).join("\r\n") + "\r\n";
    execFileSync("xclip", ["-selection","clipboard","-t","text/uri-list","-i"], {input:data,stdio:["pipe","ignore","ignore"]});
    assert.equal(execFileSync("xclip",["-selection","clipboard","-t","text/uri-list","-o"], {encoding:"utf8"}),data);
  }
  async function pasteTo(area, row, files, destination, decision) {
    await press(text(area+" span", row));
    offerClipboard(files);
    const offered = await main("window.netcatty.readClipboardFiles()");
    console.log(surface, "X11 file entries", offered.map(file => [file.name,file.isDirectory]));
    xdo("key","ctrl+v");
    await until("confirmation after physical Ctrl+V", async () => (await pane()).includes("Upload clipboard files?"));
    const info = await main("(" + dialog + ").innerText");
    assert(info.split("\n").includes(destination),info);
    for (const localFile of files) assert(info.includes(path.basename(localFile)),info);
    const geometry = await main(`(async () => {
      const dialog = document.querySelector('[role=dialog]');
      await Promise.all(dialog.getAnimations().map(animation => animation.finished.catch(() => {})));
      const rect = element => {
        const bounds = element.getBoundingClientRect(), css = getComputedStyle(element);
        return {width: bounds.width, height: bounds.height, font: css.fontSize, line: css.lineHeight};
      };
      const button = label => [...dialog.querySelectorAll('button')].find(n => n.innerText.trim() === label);
      const path = [...dialog.querySelectorAll('.font-mono')].find(n => n.textContent === ${JSON.stringify(destination)});
      const active = document.activeElement;
      return {dialog: rect(dialog), cancel: rect(button('Cancel')), upload: rect(button('Upload')), path: rect(path),
        focus: active?.innerText?.trim(), cancelFocused: active === button('Cancel')};
    })()`);
    console.log(surface, files.length, decision, "geometry", JSON.stringify(geometry), info);
    await press(text("[role=dialog] button",decision));
    await until("clipboard confirmation dismissed", async () => !(await pane()).includes("Upload clipboard files?"));
    if (decision === "Upload") console.log("Transfer Center open after handing off", await main("!!document.querySelector('[data-section=global-sftp-transfer-center]')"));
  }

  try {
    fs.mkdirSync(path.join(source,folder));
    fs.writeFileSync(path.join(source,file),randomBytes(1024 * 13));
    fs.writeFileSync(path.join(source,folder,child),randomBytes(1024 * 3));
    docker("sh","-ec",'mkdir "$1"; chown nctclone "$1"', "sh", remoteRoot+"/"+targetFolder);
    if (surface === "dual") {
      await press(card,3);
      await press(text("[role=menuitem]","Open SFTP"));
    } else {
      await doubleClick(card);
    }
    const ready = () => (surface === "dual" ? main("document.body.innerText.includes('only-on-remote')") :
      main("[...document.querySelectorAll('[aria-label=\"Open SFTP\"]')].some(n=>!n.disabled&&n.getBoundingClientRect().width)"));
    const state = await until("remote SSH listing or trust",async() =>
      (await pane()).includes("Add and continue") ? "verify" : await ready() ? "ready" : null
    );
    if (state === "verify") await press(text("button","Add and continue"));
    if (surface === "sidebar") {
      await until("server accepted terminal shell",()=>docker("cat","/tmp/remote-copy-sshd.log").includes("Starting session: shell"));
      await press("[...document.querySelectorAll('[aria-label=\"Open SFTP\"]')].find(n=>!n.disabled&&n.getBoundingClientRect().width)");
    }
    await until("real remote directory",async()=>(await pane()).includes("only-on-remote"));
    const area = surface === "sidebar" ? '[data-section="terminal-sftp-panel"]' :
      '[data-section="terminal-sftp-pane"][data-sftp-pane-side="'+await main("[...document.querySelectorAll('[data-section=terminal-sftp-pane]')].find(n=>n.innerText.includes('only-on-remote')).dataset.sftpPaneSide")+'"]';
    const files = [path.join(source,file),path.join(source,folder)];
    await pasteTo(area, "only-on-remote", [files[0]], remoteRoot, "Cancel");
    await pasteTo(area, "only-on-remote", files, remoteRoot, "Cancel");
    for (const name of [file,folder]) docker("test","!","-e",remoteRoot+"/"+name);
    await pasteTo(area, targetFolder, files, remoteRoot+"/"+targetFolder, "Upload");
    for (const relative of [file,path.join(folder,child)]) {
      const digest = createHash("sha256").update(fs.readFileSync(path.join(source,relative))).digest("hex");
      const target = remoteRoot+"/"+targetFolder+"/"+relative;
      await until("OpenSSH contains exact "+relative,()=>docker("sh","-c",'test ! -f "$1" || sha256sum "$1"',"sh",target).startsWith(digest));
      docker("test","!","-e",remoteRoot+"/"+relative);
      console.log(surface,target,digest);
    }
    if (surface === "sidebar") {
      if (await main("!!document.querySelector('[data-section=global-sftp-transfer-center]')")) xdo("key","Escape");
      await press("[...document.querySelectorAll('.xterm-screen')].find(n=>n.getBoundingClientRect().width && n.getBoundingClientRect().x>=0)");
      await until("real SSH shell owns input",()=>main("document.activeElement?.classList.contains('xterm-helper-textarea')"));
      xdo("type","--clearmodifiers","--","printf ready > /tmp/clipboard-owner-shell");
      xdo("key","Return");
      await until("SSH shell still accepts input after uploads",()=>docker("sh","-c","test ! -f /tmp/clipboard-owner-shell || cat /tmp/clipboard-owner-shell")==="ready");
    }
  } finally {
    fs.rmSync(source,{force:true,recursive:true});
  }
};
