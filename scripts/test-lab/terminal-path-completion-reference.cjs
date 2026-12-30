const assert = require("node:assert/strict");
const fs = require("node:fs");
const { execFileSync } = require("node:child_process");

module.exports = async ({main, until, pid}) => {
  const spec = JSON.parse(fs.readFileSync(process.env.NETCATTY_COMPLETION_SPEC, "utf8"));
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8"}).trim();
  const shell = path => execFileSync("docker", ["exec", spec.server, "sh", "-c", 'test ! -f "$1" || /bin/cat "$1"', "sh", path], {encoding:"utf8"}).trim();
  await until("Vault home", () => main("!!document.querySelector('[data-tab-id=vault]')"));
  await main(`localStorage.setItem("netcatty_hosts_v1",${JSON.stringify(JSON.stringify([spec.host]))});
    ${spec.system ? `localStorage.setItem("netcatty:commandHistory",${JSON.stringify(JSON.stringify({version:1, entries:spec.systemHistory}))});` : ""}
    location.reload();true`);
  const xid = await until("main X11 window", () => xdo("search", "--onlyvisible", "--pid", pid, "--name", ".*").split("\n").at(-1));
  xdo("windowfocus", "--sync", xid);
  async function click(description, selector) {
    const xy = await until(description, () => main(`(()=>{const e=(${selector});if(!e)return;const r=e.getBoundingClientRect();return r.width&&r.height&&[r.x+r.width/2,r.y+r.height/2].map(Math.floor)})()`));
    xdo("mousemove", "--window", xid, ...xy, "click", "1");
  }
  await click("saved SSH", "[...document.querySelectorAll('[data-host-id=path-source] span')].find(e=>e.textContent.trim()==='Completion SSH')");
  await click("accept disposable host key", "[...document.querySelectorAll('button')].find(e=>e.innerText.trim()==='Add and continue')");
  await until("authenticated SSH PTY", () => shell("/tmp/remote-copy-sshd.log").includes("Starting session: shell"));
  await until("recording bash prompt", () => shell("/tmp/nct-ready") === "ready");
  await click("xterm", "[...document.querySelectorAll('.xterm-screen')].find(e=>e.offsetWidth && e.getBoundingClientRect().x>=0)");
  xdo("type", "--clearmodifiers", "--delay", "8", "--", "echo focused >/tmp/nct-focus");
  xdo("key", "Return");
  await until("keys reached this PTY", () => shell("/tmp/nct-focus") === "focused");
  if (spec.system) {
    await until("OpenSSH installed the two test commands", () => shell("/tmp/nct-system-ready") === "ready");
    xdo("type", "--clearmodifiers", "--delay", "58", "--", spec.systemQuery);
    const row = `Array.from(document.querySelectorAll('span')).find(n =>
      n.offsetWidth && n.parentElement?.style.cursor === "pointer" && n.textContent === ${JSON.stringify(spec.systemCandidate)})`;
    if (spec.system === "unknown") {
      await new Promise(resolve => setTimeout(resolve, 1600));
      assert(!await main(`Boolean(${row})`));
    } else {
      await until("non-prefix command history suggestion", () => main(`Boolean(${row})`));
    }
    xdo("key", "Down");
    if (spec.system !== "unknown") {
      await until("history suggestion selected", () => main(`Boolean((${row})?.parentElement?.style.boxShadow)`));
    }
    xdo("key", "Return");
    const received = await until("OpenSSH received the command after acceptance", () => shell("/tmp/nct-system"));
    assert.equal(received, spec.system === "unknown" ? "typed" : "selected");
    console.log(spec.system, "OS accepted the command", received);
    return;
  }
  if (spec.picker) {
    const chip = "[...document.querySelectorAll('button[aria-label^=\"Current directory:\"]')].find(n=>n.offsetWidth)";
    if (!await main(`!!(${chip})`)) {
      await click("Compose Bar","[...document.querySelectorAll('button[aria-label=\"Compose Bar\"]')].find(n=>n.offsetWidth)");
    }
    await click("current directory chip",chip);
    if (spec.available) {
      await until("Compose SFTP directory",()=>main("[...document.querySelectorAll('[role=option]')].some(n=>n.textContent.trim()==='nctfolder-lab')"));
      console.log("Compose SFTP list returned nctfolder-lab");
    } else {
      await until("sshd refused Compose SFTP",()=>shell("/tmp/remote-copy-sshd.log").includes("subsystem not found"));
      const error = await until("picker error",()=>main("[...document.querySelectorAll('[role=alert],[role=status]')].map(n=>n.textContent).find(t=>/unavailable|read this directory/i.test(t))"));
      assert(!await main("[...document.querySelectorAll('[role=option]')].some(n=>n.textContent.trim()==='nctfolder-lab')"));
      console.log("Compose SFTP failure:",error);
    }
    return;
  }
  if (spec.split) {
    xdo("key","ctrl+shift+d");
    await until("two connected SSH shells", () => shell("/tmp/remote-copy-sshd.log").split("Starting session: shell").length === 3);
    console.log("split xterm bounds",await main("JSON.stringify([...document.querySelectorAll('.xterm-screen')].map(n=>n.getBoundingClientRect().toJSON()))"));
    const panes = await until("two visible xterms", () => main(`(() => {
      const rects = [...document.querySelectorAll(".xterm-screen")].map(n=>n.getBoundingClientRect())
        .filter(r=>r.width&&r.height&&r.x>=0&&r.right<=innerWidth+2).sort((a,b)=>a.y-b.y||a.x-b.x);
      return rects.length===2 && (Math.abs(rects[0].x-rects[1].x)>80 || Math.abs(rects[0].y-rects[1].y)>80) && rects.map(r=>[r.x+r.width/2,r.y+r.height/2].map(Math.floor));
    })()`));
    for (const [i, side] of ["left","right"].entries()) {
      xdo("mousemove","--window",xid,...panes[i],"click","1");
      xdo("type","--delay","55","--","pathpane "+side);
      xdo("key","Return");
      await until(side+" terminal CD",()=>shell("/tmp/nct-"+side+"-tty"));
    }
    assert.notEqual(shell("/tmp/nct-left-tty"),shell("/tmp/nct-right-tty"));
    for (const [i, side] of [[1,"right"],[0,"left"],[1,"right"]]) {
      execFileSync("docker",["exec",spec.server,"rm","-f","/tmp/nct-argument","/tmp/nct-output"]);
      xdo("mousemove","--window",xid,...panes[i],"click","1");
      xdo("type","--delay","58","--","cat ./nctpath-rep");
      const name="nctpath-report "+side+".txt";
      const row = `[...document.querySelectorAll('span')].find(e=>e.children.length===0 && e.textContent===${JSON.stringify(name)} && e.offsetWidth)`;
      await until(side+" relative filename candidate",()=>main(`!!(${row})`));
      xdo("key","Down","Return");
      const arg=await until(side+" shell argument",()=>shell("/tmp/nct-argument"));
      assert.equal(arg,"./"+name);
      assert.equal(shell("/tmp/nct-output"),"pane-"+side);
      console.log(side,shell("/tmp/nct-"+side+"-tty"),arg,shell("/tmp/nct-output"));
    }
    return;
  }
  if (spec.folder) {
    xdo("type","--delay","58","--","cat /home/nctclone/nctfold");
    const label = name => `[...document.querySelectorAll('span')].find(e=>e.children.length===0 && e.textContent===${JSON.stringify(name)} && e.offsetWidth)`;
    await until("parent directory candidate",()=>main(`!!(${label("nctfolder-lab/")})`));
    xdo("key","Down");
    await until("folder preview lists child",()=>main(`!!(${label("child.txt")})`));
    xdo("key","Right");
    xdo("key","Return","Return");
    const argument = await until("shell executed nested candidate",()=>shell("/tmp/nct-argument"));
    assert.equal(argument, "/home/nctclone/nctfolder-lab/child.txt");
    assert.equal(shell("/tmp/nct-output"), "nested-proof");
    console.log("Right entered the directory panel and shell read",argument,shell("/tmp/nct-output"));
    return;
  }
  xdo("type", "--clearmodifiers", "--delay", "58", "--", spec.query);
  const label = `[...document.querySelectorAll('span')].find(e=>e.children.length===0 && e.textContent===${JSON.stringify(spec.name)} && e.offsetWidth)`;
  await until("remote path in the xterm suggestions", () => main(`!!(${label})`));
  const layout = await main(`(() => {
    const icon = (${label}).parentElement.querySelector('svg');
    return [icon, icon.parentElement].map(e => [e.getBoundingClientRect().width, e.getBoundingClientRect().height]);
  })()`);
  assert.deepEqual(layout, [[14, 14], [18, 18]]);
  console.log("Visible xterm path suggestion", spec.name, "icon and box", layout);
  xdo("key", "Down", "Return");
  const argument = await until("shell executed candidate", () => shell("/tmp/nct-argument"));
  const output = shell("/tmp/nct-output");
  assert.equal(argument,spec.expected);
  assert.equal(output,spec.proof);
  console.log("Terminal accepted argument", JSON.stringify(argument), "and produced", JSON.stringify(output));
};
