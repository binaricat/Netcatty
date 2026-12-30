// Full Electron renderer and real SSH + TigerVNC. CDP reads bounds and final probe output.
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");
const exec = (...args) => execFileSync(args[0], args.slice(1).map(String), {encoding: "utf8", stdio: ["ignore", "pipe", "ignore"]}).trim();

module.exports = async function check(main, until, pid) {
  const {host, container, fingerprint} = JSON.parse(fs.readFileSync(process.env.NETCATTY_DESKTOP_PROBE_SPEC));
  const loaded = () => main("!!document.querySelector('[data-tab-id=vault]')");
  await until("Vault renderer", loaded, 90000);
  await main(`localStorage.setItem("netcatty_hosts_v1",${JSON.stringify(JSON.stringify([host]))}); true`);
  await main("location.reload(); true");
  await until("host after reload", () => main("!!document.querySelector('[data-host-id=desktop-probe]')"), 90000);
  const xid = exec("xdotool","search","--all","--onlyvisible","--pid",pid,"--name","Vaults").split(/\s+/)[0];
  const input = (...args) => exec("xdotool","windowraise",xid,"windowfocus","--sync",xid,...args);
  async function click(name, expression, mouse = 1) {
    await until("pointer on " + name, async () => {
      const bounds = await main(`(() => {
        const e=${expression};
        if (!e) return;
        e.scrollIntoView({block:"nearest"});
        const r=e.getBoundingClientRect();
        return r.width>0&&r.height>0&&[r.x+r.width/2,r.y+r.height/2];
      })()`);
      if (!bounds) return false;
      input("mousemove","--window",xid,...bounds.map(Math.floor));
      await delay(70);
      return main(`(${expression})?.matches(':hover')`);
    });
    input("click",mouse);
  }
  const choice = text => `[...document.querySelectorAll('button')].find(e=>e.textContent.trim()===${JSON.stringify(text)} && e.getBoundingClientRect().y>80)`;
  await click("host context menu","document.querySelector('[data-host-id=desktop-probe]')",3);
  await click("edit host","[...document.querySelectorAll('[role=menuitem]')].find(e=>/^Edit(?: host)?$/i.test(e.textContent.trim()))");
  const protocol = process.env.NETCATTY_PROBE_PROTOCOL || "vnc";
  if (protocol === "vnc") {
    // The aside slides in from the right. Wait for its radio to occupy its
    // final position before clicking, then confirm the actual selected tab.
    const vnc = 'document.querySelector("[data-primary-protocol=vnc]")';
    await until("stable VNC control", async () => {
      const position = () => main(`(${vnc})?.getBoundingClientRect().x`);
      const start = await position();
      await delay(300);
      return start > 0 && start === await position();
    });
    await click("VNC protocol", vnc);
    await until("companion VNC tab is selected",()=>main(`(${vnc}).getAttribute("aria-checked")==="true"`));
  }
  await click("Test Connection","document.querySelector('button[aria-label=\"Test Connection\"]')");
  const present = () => main(`!!(${choice("Add and continue")})`);
  const authLog = () => exec("docker","exec",container,"cat","/tmp/desktop-ssh.log");
  const wires = () => exec("docker","exec",container,"sh","-c","test -f /tmp/probe-client && cat /tmp/probe-client || true");
  try {
    await until("desktop test receives unknown SSH host key", present);
  } catch (error) {
    console.log("visible test", (await main("document.body.innerText")).split("\n").slice(-24));
    console.log("server events", authLog().split("\n").slice(-6));
    throw error;
  }
  assert((await main("document.body.innerText")).includes(fingerprint.replace(/^SHA256:/,"")));
  assert.equal(await main('document.querySelector("[data-primary-protocol][aria-checked=true]")?.dataset.primaryProtocol'), protocol);
  const backdrop = await main(`(() => {
    const close=${choice("Close")};
    const scrim=close?.closest(".absolute.inset-0.z-20");
    if (!scrim) return;
    const bounds=scrim.getBoundingClientRect();
    const x=Math.floor(bounds.x+20), y=Math.floor(bounds.y+bounds.height/2);
    return document.elementFromPoint(x,y)===scrim && [x,y];
  })()`);
  assert(backdrop, "backdrop is outside the connection card");
  input("mousemove","--window",xid,...backdrop,"click",1);
  await delay(200);
  assert(await present());
  input("key","Escape"); await delay(400);
  console.log("After Escape host-key challenge",await present());
  assert(await present());
  await click("reject current key",choice("Close"));
  await until("OpenSSH rejects before authentication", () => authLog().includes("[preauth]"));
  assert(!authLog().includes("Accepted password"));
  assert.equal(wires(),"");
  await click("close test result",choice("Close"));
  await click("Test Connection again","document.querySelector('button[aria-label=\"Test Connection\"]')");
  await until("same unknown key appears again", present);
  await click("Continue once",choice("Continue"));
  await until("server accepts SSH account", ()=> authLog().includes("Accepted password for jumpfixture"));
  if (protocol === "ssh") {
    assert.equal(wires(), "");
    assert.deepEqual(await main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1') || '[]')"), []);
    console.log("The SSH test retained the host key until an explicit decision, rejected, and accepted once.");
    return;
  }
  await until("RFB handshake passed through SSH",()=> wires().startsWith("RFB 003."));
  await until("VNC test result",()=>main("!!document.querySelector('[data-testid=remote-desktop-probe-summary]')"));
  assert.deepEqual(await main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1') || '[]')"),[]);
  console.log("Edited VNC companion was tested through SSH, rejected then accepted once, and exchanged RFB greetings with TigerVNC.");
};
