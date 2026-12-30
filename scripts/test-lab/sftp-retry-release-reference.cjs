const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

module.exports = async ({ spec, main, until, press, text, xdo, xid, exec, pane, attach }) => {
  const surface = process.env.NETCATTY_SFTP_RETRY_SURFACE || "dual";
  const hidden = process.env.NETCATTY_SFTP_RETRY_HIDDEN === "1";
  if (hidden) assert.equal(surface,"vault");
  const sidebar = surface.startsWith("sidebar");
  const global = surface.endsWith("vault");
  const external = sidebar || surface.startsWith("dual-external");
  assert(["dual", "vault", "dual-external", "dual-external-vault", "sidebar", "sidebar-vault"].includes(surface));
  const centerSelector = '[data-section="global-sftp-transfer-center"]';
  const queueSelector = '[data-section="terminal-sftp-transfer-queue"]';
  const rowSelector = '[data-section="global-sftp-transfer-row"]';
  const localDir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-sftp-retry-source-"));
  const remoteDir = "/home/nctclone/retry-target";
  const name = "retry-proof.txt";
  const source = "unique upload bytes";
  const existing = "independent remote bytes";
  const docker = (...args) => exec("docker", ["exec", spec.container, ...args]);
  const wantedRow = "[...document.querySelectorAll("+JSON.stringify(rowSelector)+")].find(n=>n.textContent.includes("+JSON.stringify(name)+"))";
  const query = selector => selector===rowSelector ? wantedRow : selector.startsWith(rowSelector+" ") ?
    "("+wantedRow+")?.querySelector("+JSON.stringify(selector.slice(rowSelector.length).trim())+")" :
    "document.querySelector(" + JSON.stringify(selector) + ")";
  const paneSelector = side => '[data-section="terminal-sftp-pane"][data-sftp-pane-side="' + side + '"]';

  const sshView = process.env.NETCATTY_SFTP_RETRY_VIEW === "ssh";
  const inspect = () => main(`(() => {
    const e=document.activeElement,dialog=document.querySelector('[role=dialog]:has([aria-label*="already exists"])');
    const row=[...document.querySelectorAll('[data-section=global-sftp-transfer-row]')].find(n=>n.textContent.includes("retry-proof.txt"));
    const path=e=>e?([e.tagName,e.getAttribute('role'),e.getAttribute('aria-label'),e.dataset.section,e.getAttribute('data-tab-id'),e===document.body?'':((e.innerText||'').trim().slice(0,50))]):null;
    return {active:path(e), dialog:path(dialog?.querySelector('h2,[role=heading]')),
       title:dialog?.querySelector('[aria-label*="already exists"]')?.getAttribute('aria-label'), ownerQueue:[...document.querySelectorAll('[data-section=terminal-sftp-transfer-queue]')].map(n=>[!!n.getBoundingClientRect().width,n.innerText.includes('retry-proof.txt')]),
       center:!!row, inline:row?[...row.querySelectorAll('button')].map(b=>b.innerText||b.ariaLabel):null};
  })()`);
  async function doubleClick(element, edge = false) {
    const point = await until("visible " + element, () => main(
      "(() => {const r=(" + element + ")?.getBoundingClientRect(); return r?.width && " +
      "[Math.round(" + (edge ? "r.right-3" : "r.x+r.width/2") + "), Math.round(r.y+r.height/2)]})()"
    ));
    xdo("mousemove", "--window", xid, ...point, "click", "--repeat", "2", "--delay", "65", "1");
  }

  async function navigate(side, directory) {
    const selector = paneSelector(side) + ' [data-section="terminal-sftp-path"]';
    await doubleClick(query(selector), true);
    await until("path input focused", () =>
      main("document.activeElement.matches(" + JSON.stringify(selector + " input") + ")")
    );
    xdo("key", "ctrl+a");
    xdo("type", "--clearmodifiers", "--", directory);
    await until("typed directory", () => main("document.activeElement.value === " + JSON.stringify(directory)));
    xdo("key", "Return");
  }

  try {
    fs.writeFileSync(path.join(localDir, name), source);
    docker("mkdir", "-m", "755", remoteDir);
    docker("touch", remoteDir + "/readable-marker");
    const fillers=hidden ? Array.from({length:5},(_,i)=>"newer-"+i+".txt") : [];
    for(const file of fillers)fs.writeFileSync(path.join(localDir,file),file);
    if (sidebar) {
      await doubleClick(query("[data-host-id=tools-ssh]"));
    } else {
      await press(query("[data-host-id=tools-ssh]"), 3);
      await press(text("[role=menuitem]", "Open SFTP"));
    }
    const state = await until("SSH trust or directory listing", async () => {
      const contents = await pane();
      if (contents.includes("Add and continue")) return "verify";
      if (sidebar && docker("cat","/tmp/remote-copy-sshd.log").includes("Starting session: shell")) return "shell";
      if (contents.includes("only-on-remote")) return "ready";
    });
    if (state === "verify") await press(text("button", "Add and continue"));
    if (sidebar) {
      await until("accepted SSH shell", () => docker("cat","/tmp/remote-copy-sshd.log").includes("Starting session: shell"));
      await press("[...document.querySelectorAll('[aria-label=\"Open SFTP\"]')].find(n=>!n.disabled&&n.getBoundingClientRect().width)");
    }
    await until("authenticated SSH listing", async () => (await pane()).includes("only-on-remote"));
    const remote = await main("[...document.querySelectorAll('[data-section=terminal-sftp-pane]')]" +
      ".find(n=>n.innerText.includes('only-on-remote')).dataset.sftpPaneSide");
    const local = remote === "left" ? "right" : "left";
    if (process.env.NETCATTY_SFTP_BATCH_CONFLICT_KEYS === "1") {
      return await require("./sftp-conflict-batch-reference.cjs")({
        local, remote, localDir, remoteDir, docker, navigate, press, main, until, xdo, paneSelector,
      });
    }
    await navigate(remote, remoteDir);
    await until("SSH user can list the read-only directory", () =>
      main("(" + query(paneSelector(remote)) + ").innerText.includes('readable-marker')")
    );
    if (external) {
      const filePane = sidebar ? '[data-section="terminal-sftp-panel"]' : paneSelector(remote);
      await press(text(filePane + " span", "readable-marker"));
      const clipboard = require("node:url").pathToFileURL(path.join(localDir, name)).href + "\r\n";
      require("node:child_process").execFileSync("xclip",["-selection","clipboard","-t","text/uri-list","-i"],
        {input:clipboard,stdio:["pipe","ignore","ignore"]});
      xdo("key","ctrl+v");
      await until("clipboard confirmation knows remote directory",()=>main("document.querySelector('[role=dialog]')?.innerText.includes("+JSON.stringify(remoteDir)+")"));
      await press(text("[role=dialog] button","Upload"));
    } else {
      await navigate(local, localDir);
      await doubleClick(text(paneSelector(local) + " span", name));
    }
    const error = await until("server denied upload", async () =>
      (await pane()).split("\n").find(line => line.includes("Permission denied"))
    );
    const centerOpen = () => main("!!("+query(centerSelector)+")");
    if (await centerOpen()) {
      xdo("key","Escape");
      await until("automatic transfer center closed",async()=>!await centerOpen());
    }
    const queueRetry = query(queueSelector + ' button[aria-label="Retry: ' + name + '"]');
    const metrics = element => main("(()=>{const n=(" + element + "),r=n?.getBoundingClientRect();" +
      "return n && {label:n.ariaLabel || n.innerText,width:r.width,height:r.height,font:getComputedStyle(n).fontSize}})()");
    console.log(surface, "initial error", error, "owner queue Retry", await metrics(queueRetry));
    if (hidden) {
      docker("chown","nctclone",remoteDir);
      for(const file of fillers){
        await doubleClick(text(paneSelector(local)+" span",file));
        await until("real filler upload "+file,()=>{try{return docker("cat",remoteDir+"/"+file)===file}catch{return false}});
        docker("rm",remoteDir+"/"+file);
        if(await centerOpen()){xdo("key","Escape");await until("automatic transfer center closed",async()=>!await centerOpen());}
      }
      const localRows=await main("[...document.querySelectorAll('[data-section=terminal-sftp-transfer-row]')].map(n=>n.innerText)");
      console.log("original no longer in visible compact queue",JSON.stringify(localRows));
      assert.equal(localRows.length,5);
      assert(!localRows.some(label=>label.includes(name)));
    }
    let peer;
    if (process.env.NETCATTY_SFTP_RETRY_PEER === "1") {
      const sourceSession={id:"retry-peer-local",protocol:"local",hostId:"retry-peer",hostLabel:"Retry observer",hostname:"localhost",username:"",localShell:"/bin/sh",status:"connected"};
      const opened=await main("window.netcatty.openSessionInNewWindow("+JSON.stringify({title:"Retry observer",sourceSession,localShellType:"posix"})+")");
      assert.equal(opened.success,true);
      peer=await attach("#/session-window");
      const button=await until("peer global center control",()=>peer(`(()=>{const r=document.querySelector('[data-section=global-sftp-transfer-toggle]')?.getBoundingClientRect();return r?.width&&[r.x+r.width/2,r.y+r.height/2]})()`));
      await peer("document.title='Peer Retry Observer';true");
      const peerXid=await until("peer native window id",()=>{try{return exec("xdotool",["search","--onlyvisible","--name","^Peer Retry Observer$"]).split(/\s+/)[0]}catch{}});
      exec("xdotool",["windowraise",peerXid,"windowfocus","--sync",peerXid,"mousemove","--window",peerXid,...button.map(n=>String(Math.round(n))),"click","1"]);
      await until("actual peer transfer center opened",()=>peer("!!document.querySelector('[data-section=global-sftp-transfer-center]')"));
      const failed=await peer(`[...document.querySelectorAll('[data-section=global-sftp-transfer-row]')].map(n=>[n.dataset.transferStatus,n.innerText,[...n.querySelectorAll('button')].map(b=>[b.ariaLabel,b.disabled])])`);
      assert(failed.some(([status,label,buttons])=>status==="failed" && label.includes(name) && buttons.some(([action,disabled])=>action==="Retry"&&!disabled)));
      console.log("peer before retry",JSON.stringify(failed));
      xdo("mousemove","--window",xid,"10","10");
    }
    if (global) {
      await press(query("[data-tab-id=vault]"));
      await until("Vault active with original host card",()=>main("document.querySelector('[data-host-id=tools-ssh]')?.getBoundingClientRect().width > 0"));
      if (sshView) {
        await doubleClick(query("[data-host-id=tools-ssh]"));
        await until("actual second SSH shell",()=>docker("cat","/tmp/remote-copy-sshd.log").includes("Starting session: shell"));
        await press("[...document.querySelectorAll('[aria-label=\"Open SFTP\"]')].find(n=>!n.disabled&&n.getBoundingClientRect().width)");
        await until("different sidebar owner listing",()=>main("document.querySelector('[data-section=terminal-sftp-panel]')?.innerText.includes('only-on-remote')"));
      }
      await press(query('[data-section="global-sftp-transfer-toggle"]'));
      await until("global transfer center shows failed task",()=>main("("+wantedRow+")?.dataset.transferStatus==='failed'"));
    }
    const retry = global ? query(rowSelector + ' button[aria-label="Retry"]') : queueRetry;
    const retryBounds = await metrics(retry);
    assert(retryBounds && retryBounds.width > 0 && retryBounds.height > 0);
    console.log(surface, "actionable Retry", retryBounds);
    const target = remoteDir + "/" + name;
    docker("test", "!", "-e", target);
    docker("chown", "nctclone", remoteDir);
    docker("sh", "-ec", 'printf %s "$1" > "$2"', "sh", existing, target);
    const modalSelector = '[role=dialog]:has([aria-label*="already exists"])';
    const decision = process.env.NETCATTY_SFTP_RETRY_DECISION || "Skip";
    const control = process.env.NETCATTY_RETRY_CONTROL || "dialog";
    assert(["Stop", "Skip", "Duplicate", "Replace"].includes(decision));
    assert(["dialog", "row"].includes(control));
    assert(control !== "row" || global, "Only the global Transfer Center has inline conflict buttons.");
    // A transient upload error toast can cover the queue's Retry button.
    const canHitRetry = () => main("(()=>{const n=(" + retry + "),r=n.getBoundingClientRect();" +
      "return n.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))})()");
    if(hidden && !(await canHitRetry())){
      const point=await main("(()=>{const r=document.querySelector('[data-section=global-sftp-transfer-list]').getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()");
      xdo("mousemove","--window",xid,...point,"click","--repeat","7","5");
    }
    await until("Retry unobstructed at its center", canHitRetry);
    console.log(surface,"before physical Retry",JSON.stringify(await inspect()));
    await press(retry);

    if (external) {
      // The release external upload controller retries the original stream directly.
      await until("external upload retry wrote the source to the existing destination", () => docker("cat", target) === source);
      const statusRow = global ? rowSelector : '[data-section="terminal-sftp-transfer-row"]';
      await until("restarted upload completed", () => main("document.querySelector(" + JSON.stringify(statusRow) + ")?.dataset.transferStatus === 'completed'"));
      assert.equal(await main("!!(" + query(modalSelector) + ")"), false);
      assert.equal(fs.readFileSync(path.join(localDir, name), "utf8"), source);
      if (global && !sshView) assert.equal(await main("document.querySelector('[data-tab-id=vault]').dataset.state"), "active");
      console.log(surface, "external upload retried without a decision; final server bytes", docker("cat", target));
      return;
    }

    const actions = control === "row" ? rowSelector + " button" : modalSelector + " button";
    await until("conflict dialog displayed", () => main("!!(" + query(modalSelector) + ")"));
    assert.equal(docker("cat", target), existing);
    const names = ["Stop", "Skip", "Duplicate", "Replace"];
    const dialogSize = await metrics(query(modalSelector));
    console.log(surface, "foreground dialog size", [dialogSize.width, dialogSize.height]);
    for (const container of [modalSelector, ...(global ? [rowSelector] : [])]) {
      console.log(surface, container, "conflict controls",
        await Promise.all(names.map(label => metrics(text(container + " button", label)))));
    }
    await main("(async()=>{for(const d of document.querySelectorAll('[role=dialog]')) " +
      "await Promise.all(d.getAnimations().map(a=>a.finished.catch(()=>{})));return true})()");
    const focus = await main("document.activeElement?.innerText?.trim()");
    console.log(surface, "initial conflict focus", focus);
    assert.equal(focus, "Replace");
    const visible=await inspect();
    console.log(surface,"foreground conflict",JSON.stringify(visible));
    assert.equal(visible.title,"File Conflict: "+name+" already exists");
    if(global) assert(names.every(choice=>visible.inline.includes(choice)));
    if(sshView) assert(!visible.ownerQueue.some(([,showsFile])=>showsFile));
    if(peer){
      const view=await peer(`({modal:!!document.querySelector('[role=dialog]:has([aria-label*="already exists"])'),rows:[...document.querySelectorAll('[data-section=global-sftp-transfer-row]')].map(n=>[n.dataset.transferStatus,n.innerText])})`);
      console.log("peer while source waits",JSON.stringify(view));
      assert.equal(view.modal,false);
      assert(view.rows.some(([status,label])=>status==="failed"&&label.includes(name)));
    }
    if (global && !sshView) assert.equal(await main("document.querySelector('[data-tab-id=vault]').dataset.state"), "active");
    const intent = text(actions, decision);
    const onTop = await main("(()=>{const n=(" + intent + "),r=n.getBoundingClientRect();" +
      "return n.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))})()");
    assert.equal(onTop, control === "dialog");
    if (process.env.NETCATTY_SFTP_RETRY_KEYS === "1") {
      assert.equal(control,"dialog");
      assert.equal(decision,"Skip");
      const cycle = ["Replace","Close","Stop","Skip","Duplicate"];
      for (const step of [1,-1]) {
        for (let index=1; index<=cycle.length; index++) {
          const expected = cycle[(step*index + cycle.length) % cycle.length];
          xdo("key", step===1 ? "Tab" : "shift+Tab");
          await until("focus on "+expected,()=>main("document.activeElement?.innerText?.trim() === "+JSON.stringify(expected)));
        }
      }
      xdo("key","Escape");
      console.log(surface,"conflict focus cycled in both directions; Escape requested Skip");
    } else {
      await main("window.retryPointer=null;document.addEventListener('pointerdown', e=>{" +
        "window.retryPointer={button:e.target.closest('button')?.innerText,backdrop:e.target.matches('div.fixed.inset-0[data-state=open]')}" +
        "},{once:true,capture:true});true");
      await press(intent);
      const pointer = await until("physical pointerdown observed", () => main("window.retryPointer"));
      if (control === "row") assert.equal(pointer.backdrop, true);
      else assert.equal(pointer.button, decision);
      console.log(surface, "actual pointer for", control, decision, pointer);
    }
    await until("decision closed the conflict", () => main("!(" + query(modalSelector) + ")"));
    await new Promise(resolve=>setTimeout(resolve,300));
    const dismissed=await inspect();
    console.log(surface,"after decision",JSON.stringify(dismissed));
    if(process.env.NETCATTY_SFTP_RETRY_KEYS==="1"){
      assert.equal(dismissed.active[0],"BODY");
      assert.equal(dismissed.center,global);
    }
    // The original modal is in front even on Vault. An outside click maps to Skip.
    const duplicated = decision === "Duplicate" && onTop;
    const replaced = decision === "Replace" && onTop;
    if (global) {
      const expectedStatus = duplicated || replaced ? "completed" : "cancelled";
      await until("global row reached " + expectedStatus, () => main(
        "("+wantedRow+")?.dataset.transferStatus === " + JSON.stringify(expectedStatus)
      ));
      xdo("key", "Escape");
      await until("Transfer Center closed on the selected surface", () => main(
        (sshView ? "!!document.querySelector('[data-section=terminal-sftp-panel]')" : "document.querySelector('[data-tab-id=vault]')?.dataset.state === 'active'") +
        " && !(" + query(centerSelector) + ")"
      ));
    }
    const files = () => docker("find", remoteDir, "-maxdepth", "1", "-type", "f", "-printf", "%f\n").split("\n");
    if (duplicated) {
      const renamed = await until("additional remote file has the source bytes", () => files()
        .filter(file => file !== name && file !== "readable-marker")
        .find(file => docker("cat", remoteDir + "/" + file) === source)
      );
      assert.equal(files().length, 3);
      console.log("Duplicate uploaded", renamed, source);
    } else {
      assert.deepEqual(files().sort(), ["readable-marker", name].sort());
    }
    const expected = replaced ? source : existing;
    await until("destination contains the expected bytes", () => docker("cat", target) === expected);
    assert.equal(fs.readFileSync(path.join(localDir, name), "utf8"), source);
    console.log("Retry", decision, "reached requested button", onTop, "remote bytes", docker("cat", target), "local source", source);
  } finally {
    fs.rmSync(localDir, {recursive: true, force: true});
  }
};
