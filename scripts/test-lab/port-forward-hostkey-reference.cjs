// Called by session-window-reference.cjs after launching the production renderer.
const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const net = require("node:net");
const {setTimeout: delay} = require("node:timers/promises");

const exec = (...args) => execFileSync(args[0], args.slice(1).map(String), {
  encoding: "utf8", stdio: ["ignore", "pipe", "ignore"]
}).trim();

function readBanner(port) {
  return new Promise(resolve => {
    const socket = net.connect({host: "127.0.0.1", port});
    const finish = value => {
      socket.destroy();
      resolve(value);
    };
    socket.once("error", () => finish(""));
    socket.setTimeout(600, () => finish(""));
    socket.once("data", data => finish(data.toString()));
  });
}

module.exports = async function verify(main, until, pid) {
  const {hosts, rules, servers} = JSON.parse(fs.readFileSync(process.env.NETCATTY_TEST_FORWARD_SPEC));
  const mode = process.env.NETCATTY_PF_CASE || "auto";
  const button = label => `[...document.querySelectorAll('button')].find(el =>
    [el.textContent.trim(), el.title, el.getAttribute('aria-label')].includes(${JSON.stringify(label)}))`;
  const active = () => main("[document.activeElement.tagName, document.activeElement.textContent.trim().slice(0,40)]");
  const known = () => main("JSON.parse(localStorage.getItem('netcatty_known_hosts_v1') || '[]').map(h => [h.port,h.fingerprint])");
  const vaultReady = () => main("!!document.querySelector('[data-tab-id=vault]')");
  await until("Vault is ready", vaultReady);
  for (const [key, value] of [["netcatty_hosts_v1", hosts], ["netcatty_port_forwarding_v1", rules]]) {
    await main(`localStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(JSON.stringify(value))})`);
  }
  if (["auto", "bulk"].includes(mode)) exec("docker", "pause", servers[1].id);
  await main("location.reload(); true");
  await until("reloaded Vault", vaultReady);
  const xid = exec("xdotool", "search", "--all", "--onlyvisible", "--pid", pid, "--name", "Vaults").split(/\s+/)[0];
  const input = (...args) => exec("xdotool", "windowraise", xid, "windowfocus", "--sync", xid, ...args);
  async function click(description, expression, count = 1, pointer = 1) {
    const bounds = await until(description, () => main(`(() => {
      const element = ${expression};
      if (!element) return;
      const r = element.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && [r.x+r.width/2,r.y+r.height/2,r.width,r.height,getComputedStyle(element).fontSize];
    })()`));
    input("mousemove", "--window", xid, ...bounds.slice(0, 2).map(Math.floor), "click", "--repeat", count, pointer);
    return bounds.slice(2);
  }
  if (["terminal", "sftp"].includes(mode)) {
    const host = "document.querySelector('[data-host-id=relay-0]')";
    await click("open host row", host, mode === "terminal" ? 2 : 1, mode === "terminal" ? 1 : 3);
    if (mode === "sftp") {
      await click("open Vault SFTP", `[...document.querySelectorAll('[role=menuitem]')].find(n=>n.textContent.includes("SFTP"))`);
    }
    const challenge = () => main(`!!(${button("Add and continue")})`);
    await until("show host key", challenge);
    if (mode === "sftp") assert.deepEqual(await active(), ["BUTTON", "Close"]);
    input("key", "Escape");
    if (mode === "terminal") {
      await delay(400);
      assert(await challenge());
      await click("terminal verification Close", `[...document.querySelectorAll('button')].find(n=>n.textContent.trim()==="Close" && n.getBoundingClientRect().y>80)`);
    }
    await until("key refused", async () => !(await challenge()));
    assert.deepEqual(await known(), []);
    return;
  }
  assert(["bulk", "auto"].includes(mode));
  if (mode === "bulk") {
    await click("Port Forwarding navigation", button("Port Forwarding"));
    await click("Start all", button("Start all"));
  }
  const dialog = "[data-port-forward-host-key-dialog=true]";
  async function expectKey(server, focus) {
    const fingerprint = server.fingerprint.replace(/^SHA256:/, "");
    await until("host key matches responding OpenSSH server", () => main(`document.querySelector('${dialog}')?.innerText.includes(${JSON.stringify(fingerprint)})`));
    console.log("host key focus", await active());
    await until("focus on " + focus, async () => (await active()).join("/") === "BUTTON/" + focus);
  }
  async function decide(label) {
    const bounds = await click(label, `[...document.querySelectorAll('${dialog} button')].find(n=>n.textContent.trim()===${JSON.stringify(label)})`);
    assert.equal(bounds[1], 28);
    assert.equal(bounds[2], "11px");
    console.log(label, bounds);
  }
  await expectKey(servers[0], "Close");
  exec("docker", "unpause", servers[1].id);
  const secondConnected = () => exec("docker", "exec", servers[1].id, "cat", "/tmp/sshd.log").includes("Connection from");
  if (mode === "auto") {
    await until("both automatic handshakes pending", secondConnected);
  } else {
    await delay(400);
    assert(!secondConnected());
  }
  for (const rule of rules) assert.equal(await readBanner(rule.localPort), "");
  if (mode === "auto") {
    await decide("Continue");
    await until("tunnel A delivers its own banner", async () => (await readBanner(rules[0].localPort)).includes("tunnel-A"));
  } else {
    input("key", "Escape");
  }
  await expectKey(servers[1], mode === "auto" ? "Continue" : "Close");
  assert.equal(await readBanner(rules[1].localPort), "");
  assert.deepEqual(await known(), []);
  await decide("Add and continue");
  await until("tunnel B delivers its own banner", async () => (await readBanner(rules[1].localPort)).includes("tunnel-B"));
  await until("B persisted", async () => (await known()).some(([port]) => port === hosts[1].port));
  assert.deepEqual(await known(), [[hosts[1].port, servers[1].fingerprint.replace(/^SHA256:/, "")]]);
  if (mode === "bulk") assert.equal(await readBanner(rules[0].localPort), "");
};
