const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");

// Runs inside the pinned release renderer against the same disposable OpenSSH server as GPUI.
module.exports = async function peerSshReference({main, attach, until}) {
  const {NETCATTY_PEER_CONTAINER: container, NETCATTY_PEER_PORT: port, NETCATTY_PEER_PASSWORD: password} = process.env;
  assert(container && port && password);
  const host = {id:"peer-source", label:"Peer SSH ownership", protocol:"ssh", hostname:"127.0.0.1",
    username:"nctclone", authMethod:"password", password, port:Number(port), os:"linux", tags:[]};
  const tabs = page => page("[...document.querySelectorAll('[data-tab-id]')].map(e=>e.dataset.tabId)");
  const tab = id => `document.querySelector('[data-tab-id="${id}"]')`;
  const button = label => `[...document.querySelectorAll("button")].find(b=>[b.title,b.getAttribute("aria-label"),b.innerText.trim()].includes(${JSON.stringify(label)}))`;
  const canvas = "[...document.querySelectorAll('.xterm-screen')].find(e=>{const r=e.getBoundingClientRect();return r.width && r.height && r.x>=0 && r.y>=0 && r.x<innerWidth})";

  async function click(page, selector, right=false) {
    const [x,y] = await until("visible " + selector, () => page(`(()=>{const e=${selector};if(!e||e.disabled)return;const r=e.getBoundingClientRect();return r.width&&r.height&&[r.x+r.width/2,r.y+r.height/2]})()`));
    for (const type of ["mousePressed","mouseReleased"]) {
      await page.send("Input.dispatchMouseEvent", {type,x,y,button:right?"right":"left",clickCount:1});
    }
  }

  function readMarker(path) {
    return execFileSync("docker", ["exec",container,"sh","-c",'test ! -f "$1" || cat "$1"',"sh",path],
      {encoding:"utf8"}).trim().split("\n");
  }
  async function identity(page, marker, cwd) {
    const path = "/tmp/" + marker;
    const command = (cwd ? `cd '${cwd}' && ` : "") + `printf '%s\\n' "$$" "$(tty)" "$SSH_CONNECTION" "$PWD" > '${path}'`;
    let next = 0;
    return until("live PTY " + marker, async () => {
      const data = readMarker(path);
      if (data.length === 4) return data;
      if (Date.now() >= next) {
        next = Date.now() + 1200;
        await click(page,canvas);
        await page.send("Input.insertText",{text:command});
        for (const type of ["keyDown","keyUp"]) await page.send("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      }
    });
  }
  async function openSource(first) {
    const before = await tabs(main);
    await click(main,tab("vault"));
    const row = "[...document.querySelectorAll('[data-host-id=peer-source] span')].find(e=>e.textContent.trim()==='Peer SSH ownership')";
    await delay(350);
    await click(main,row);
    const sid = await until("saved SSH session",async () => (await tabs(main)).find(id=>!before.includes(id)));
    if (first) await click(main,button(process.env.NETCATTY_PEER_TRUST === "temporary" ? "Continue" : "Add and continue"));
    return sid;
  }

  await until("Vault", () => main("!!document.querySelector('[data-tab-id=vault]')"));
  await main(`localStorage.setItem("netcatty_hosts_v1",${JSON.stringify(JSON.stringify([host]))});location.reload();true`);
  await until("loaded saved SSH", () => main("!!document.querySelector('[data-host-id=peer-source]')"));
  const trustCase = process.env.NETCATTY_PEER_TRUST;
  for (const first of trustCase ? [true] : [true,false]) {
    const name = first ? "new-trust" : "stable-trust";
    let sourceId = await openSource(first);
    if (trustCase === "rotated") {
      await identity(main,"previously-accepted");
      sourceId = await openSource(false);
    }
    const source = await identity(main,name+"-source","/srv/source work");
    if (trustCase === "rotated") {
      const before = await main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1'))[0].fingerprint");
      // Rotate this fixture's SSH host keys. Reloading its master leaves existing authenticated PTYs alive.
      for (const alg of ["ed25519","rsa","ecdsa"]) {
        const key = "/tmp/new_host_" + alg;
        const dest = "/etc/ssh/ssh_host_" + alg + "_key";
        execFileSync("docker",["exec",container,"ssh-keygen","-q","-N","","-t",alg,"-f",key]);
        for (const suffix of ["",".pub"]) execFileSync("docker",["exec",container,"mv",key+suffix,dest+suffix]);
      }
      const daemon = execFileSync("docker",["exec",container,"cat","/run/sshd.pid"],{encoding:"utf8"}).trim();
      assert(/^\d+$/.test(daemon));
      execFileSync("docker",["exec",container,"kill","-HUP",daemon]);
      await delay(500);
      await openSource(false);
      await click(main,button("Update and continue"));
      await identity(main,"accepted-new-key");
      const after = await main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1'))[0].fingerprint");
      assert(before && after && before !== after);
      await click(main,tab(sourceId));
    }
    if (trustCase === "removed") {
      await click(main,tab("vault"));
      await delay(350);
      await click(main,button("Known Hosts"));
      await delay(300);
      await click(main,"[...document.querySelectorAll('button')].find(e=>e.querySelector('svg.lucide-trash-2') && e.getBoundingClientRect().width)");
      await click(main,"[...document.querySelectorAll('[role=alertdialog] button,[role=dialog] button')].find(b=>/^(delete|remove)$/i.test(b.innerText))");
      await until("removed stored host key",()=>main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1')||'[]').length===0"));
      await click(main,tab(sourceId));
    }
    await click(main,tab(sourceId),true);
    await click(main,"[...document.querySelectorAll('[role=menuitem]')].find(e=>e.innerText.trim()==='Copy Tab to New Window')");
    const peer = await attach("#/session-window");
    const peerTabs = await until("peer tabs",async () => {const t=await tabs(peer);return t.length===3&&t});
    assert(peerTabs.includes("vault") && peerTabs.includes("sftp") && !peerTabs.includes(sourceId));
    const copy = await identity(peer,name+"-copy");
    assert.notEqual(copy[0],source[0]);
    assert.notEqual(copy[1],source[1]);
    assert.equal(copy[2] !== source[2],trustCase ? trustCase === "rotated" : first);
    if (trustCase) {
      const count = await main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1')||'[]').length");
      assert.equal(count, trustCase === "rotated" ? 1 : 0);
      console.log("trust after",trustCase,"source and copy transport",source[2],copy[2],"persisted keys",count);
    }
    assert.equal(source[3],"/srv/source work");
    assert.equal(copy[3],"/home/nctclone");
    assert.deepEqual(await identity(main,name+"-still-live"),source);
    console.log(name, "source",source,"copy",copy);
  }
};
