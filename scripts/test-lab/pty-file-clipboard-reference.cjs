// Exercise real X11 clipboard formats through an offline Catty draft and a local Bash PTY.
const assert = require("node:assert/strict");
const {execFileSync, spawn} = require("node:child_process");
const {once} = require("node:events");
const fs = require("node:fs");
const path = require("node:path");

module.exports = async ({main, child, until, tmp}) => {
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8"}).trim();
  const query = selector => "document.querySelector(" + JSON.stringify(selector) + ")";
  const source = path.join(tmp, "document one.txt");
  fs.writeFileSync(source, "only the attached file\n");
  let xid;

  async function click(element, button=1, count=1) {
    const point = await until("visible " + element, () => main(
      "(()=>{const r=(" + element + ")?.getBoundingClientRect();return r?.width && r.height && " +
      "[Math.floor(r.x+Math.min(40,r.width/2)),Math.floor(r.y+Math.min(20,r.height/2))]})()"
    ));
    xdo("windowraise", xid, "windowfocus", "--sync", xid, "mousemove", "--window", xid, ...point,
      "click", "--repeat", count, "--delay", "60", button);
  }

  async function withSelection(mode, action) {
    const owner = spawn("/usr/bin/python3", [path.join(__dirname, "file-clipboard-owner.py"), source, mode],
      {stdio:["ignore", "pipe", "inherit"]});
    try {
      const [message] = await Promise.race([once(owner.stdout, "data"), once(owner, "exit")]);
      assert.equal(message?.toString().trim(), "READY");
      await action();
    } finally {
      owner.kill();
    }
  }

  await until("Vault mounted", () => main("!!document.querySelector('[data-tab-id=vault]')"));
  const host = {id:"local-clipboard", label:"Local clipboard shell", hostname:"localhost",
    protocol:"local", localShell:"/bin/bash", tags:[]};
  await main("localStorage.setItem('netcatty_hosts_v1'," + JSON.stringify(JSON.stringify([host])) +
    ");localStorage.setItem('netcatty_locale_v1','en');location.reload();true").catch(() => {});
  const card = query('[data-host-id="local-clipboard"]');
  await until("saved local terminal", () => main("!!(" + card + ")"));
  xid = xdo("search", "--onlyvisible", "--all", "--pid", child.pid, "--name", ".+").split(/\s+/)[0];
  await click(card, 1, 2);
  await until("Bash prompt", () => main("document.body.innerText.includes('~$') || " +
    "/[$#]\\s*$/.test(document.querySelector('.xterm-rows')?.innerText.trim()||'')"));
  const canvas = "[...document.querySelectorAll('.xterm-screen')].find(n=>n.getBoundingClientRect().x>=0 && n.getBoundingClientRect().width)";
  await click(canvas);

  const capture = path.join(tmp, "capture.py");
  fs.writeFileSync(capture, "import json, sys\nfrom pathlib import Path\nPath(sys.argv[1]).write_text(json.dumps(sys.argv[2:]))\n");
  for (const route of ["menu", "Ctrl+Shift+V"]) {
    for (const mode of ["files", "files+text", "files+text+image", "image+text"]) {
      const result = path.join(tmp, route + "-" + mode + ".json");
      xdo("type", "--clearmodifiers", "--delay", "4", "--", "python3 " + capture + " " + result + " ");
      await withSelection(mode, async () => {
        if (route === "menu") {
          await click(canvas, 3);
          await click("[...document.querySelectorAll('[role=menuitem]')].find(n=>" +
            "n.innerText.split('\\n')[0].trim()==='Paste' && n.getBoundingClientRect().width)");
        } else {
          xdo("key", "--clearmodifiers", "ctrl+shift+v");
        }
        const fileSelected = mode.startsWith("files");
        const expected = fileSelected ? path.basename(source) : "ordinary clipboard text";
        await until("Bash command line received " + route + "/" + mode, () => main(
          "document.querySelector('.xterm-rows')?.innerText.replaceAll('\\n','').split(" +
          JSON.stringify(path.basename(result)) + ").at(-1).includes(" + JSON.stringify(expected) + ")"
        ));
        xdo("key", "Return");
        await until("shell recorded arguments", () => fs.existsSync(result) && fs.statSync(result).size > 0);
        const argv = JSON.parse(fs.readFileSync(result, "utf8"));
        assert.deepEqual(argv, fileSelected ? [source] : ["ordinary", "clipboard", "text"]);
        console.log("PTY", route, mode, argv);
      });
    }
  }

  await click(query('[data-section="top-tabs-toolbar-actions"] button:has(.lucide-sparkles)'));
  const input = query('[data-section="ai-chat-input-body"] textarea');
  await click(input);
  await withSelection("files+text+image", async () => {
    await main("window.addEventListener('paste',e=>{window.observedCattyPaste=[...e.clipboardData.items]" +
      ".map(item=>[item.type,item.getAsFile()?.name || null])},{once:true,capture:true});true");
    xdo("key", "--clearmodifiers", "ctrl+v");
    const chips = "[...document.querySelectorAll('[data-section=ai-chat-panel] form div.inline-flex')]" +
      ".filter(n=>n.querySelector('button .lucide-x') && n.querySelector('span.truncate')).map(n=>n.innerText.trim())";
    const names = await until("Catty rendered clipboard attachments", async () => {
      const values = await main(chips);
      return values.length && values;
    });
    assert.deepEqual(names, [path.basename(source)]);
    assert.equal(await main("document.querySelectorAll('[data-section=ai-chat-panel] form div.inline-flex img').length"), 0);
    assert.equal(await main("(" + input + ").value"), "");
    console.log("Catty paste items", await main("window.observedCattyPaste"), "accepted chips", names);
  });
};
