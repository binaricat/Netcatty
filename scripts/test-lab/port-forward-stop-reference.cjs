const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const net = require("node:net");
const path = require("node:path");
const { setTimeout: delay } = require("node:timers/promises");

function exec(...args) {
  return execFileSync(args[0], args.slice(1).map(String), {
    encoding: "utf8", stdio: ["ignore", "pipe", "ignore"],
  }).trim();
}

function banner(port) {
  return new Promise(resolve => {
    const socket = net.connect({ host: "127.0.0.1", port });
    const finish = value => { socket.destroy(); resolve(value); };
    socket.once("error", () => finish(""));
    socket.once("close", () => resolve(""));
    socket.setTimeout(600, () => finish(""));
    socket.once("data", bytes => finish(bytes.toString().trim()));
  });
}

module.exports = async function run(main, until, pid, attach) {
  const { hosts, rules, servers, gate, remoteListen } = JSON.parse(fs.readFileSync(process.env.NETCATTY_STOP_SPEC));
  const testCase = process.env.NETCATTY_STOP_CASE || "release";
  const peerStop = testCase.startsWith("peer");
  const local = rules[1].localPort;
  if (testCase === "peer-same") {
    rules.splice(1);
    rules[0].autoStart = false;
  } else if (peerStop) {
    rules[1].autoStart = false;
  }
  const cid = servers[0].id;
  async function waitForVault() {
    const deadline = Date.now() + 90000;
    while (Date.now() < deadline) {
      if (await main("!!document.querySelector('[data-tab-id=vault]')").catch(() => false)) return;
      await delay(150);
    }
    throw new Error("The Vault renderer did not mount.");
  }
  await waitForVault();
  if (testCase === "peer-primary-close") await main("localStorage.setItem('netcatty_close_to_tray_v1','false')");
  for (const [key, value] of [["netcatty_hosts_v1", hosts], ["netcatty_port_forwarding_v1", rules]]) {
    await main(`localStorage.setItem(${JSON.stringify(key)}, ${JSON.stringify(JSON.stringify(value))})`);
  }
  await main("location.reload(); true");
  await waitForVault();
  let view = main;
  let xid = exec("xdotool", "search", "--all", "--onlyvisible", "--pid", pid, "--name", "Vaults").split(/\s+/)[0];
  const input = (...args) => exec("xdotool", "windowraise", xid, "windowfocus", "--sync", xid, ...args);

  async function click(label, selector) {
    const element = selector || `[...document.querySelectorAll('button')].find(e =>
      [e.textContent.trim(), e.title, e.getAttribute('aria-label')].includes(${JSON.stringify(label)}))`;
    await until("pointer on " + label, async () => {
      const point = await view(`(() => {
        const e = ${element};
        if (!e || e.disabled) return;
        const b = e.getBoundingClientRect();
        return b.width && b.height && [b.x + b.width / 2, b.y + b.height / 2];
      })()`);
      if (!point) return false;
      input("mousemove", "--window", xid, ...point.map(Math.floor));
      await delay(90);
      return view(`(${element})?.matches(':hover')`);
    });
    input("click", 1);
  }

  function listening() {
    const table = exec("docker", "exec", cid, "cat", "/proc/net/tcp");
    return table.split("\n").slice(1).some(line => {
      const fields = line.trim().split(/\s+/);
      return fields[1]?.endsWith(":" + remoteListen.toString(16).toUpperCase()) && fields[3] === "0A";
    });
  }
  const marker = () => exec("docker", "exec", cid, "bash", "-c",
    `exec 3<>/dev/tcp/127.0.0.1/${remoteListen} && read -r -u 3 line && echo "$line"`);
  const bothReady = async () => listening() && marker() === "reverse-A" && (await banner(local)).includes("tunnel-B");
  if (peerStop) {
    if (testCase !== "peer-same") {
      await click("Add and continue");
      await until("first SSH tunnel", () => listening() && marker() === "reverse-A");
    }
    const primary = xid;
    const sourceSession = {id: "stop-peer", protocol: "local", hostId: "local", hostLabel: "Snapshot host",
      hostname: "localhost", username: "", localShell: "/bin/sh", status: "connected"};
    assert((await main("window.netcatty.openSessionInNewWindow(" +
      JSON.stringify({title: sourceSession.hostLabel, sourceSession, localShellType: "posix"}) + ")")).success);
    const peer = await attach("#/session-window");
    await until("Vault in session window", () => peer("!!document.querySelector('[data-tab-id=vault]')"));
    await click("Port Forwarding");
    const secondary = await until("separate X11 session window", () =>
      exec("xdotool", "search", "--all", "--onlyvisible", "--pid", pid, "--name", ".*").split(/\s+/)
        .find(id => id !== primary && !exec("xdotool", "getwindowname", id).startsWith("Developer Tools")));
    function use(page, window) {
      view = page;
      xid = window;
      input("mousemove", "--window", xid, 300, 300);
    }
    const toggle = "document.querySelector('[data-rule-id=\"rule-1\"] button')";
    use(peer, secondary);
    await until("secondary window switched from the copied session to Vault", async () => {
      if (await peer("document.querySelector('[data-tab-id=vault]')?.dataset.state === 'active'")) return true;
      await click("Vaults", "document.querySelector('[data-tab-id=vault]')");
      await delay(150);
      return false;
    });
    await click("Port Forwarding");
    if (testCase === "peer-same") {
      const dials = () => (exec("docker", "exec", cid, "cat", "/tmp/sshd.log").match(/Connection from/g) || []).length;
      const original = dials();
      fs.writeFileSync(gate, "hold");
      use(main, primary);
      await click("Start all");
      await until("primary SSH reaches server", () => dials() > original);
      use(peer, secondary);
      const button = await peer(`(() => {
        const e = document.querySelector('[aria-label="Start all"]');
        const r = e.getBoundingClientRect();
        return {x: r.x + r.width / 2, y: r.y + r.height / 2, disabled: e.disabled};
      })()`);
      input("mousemove", "--window", secondary, Math.floor(button.x), Math.floor(button.y), "click", 1);
      await delay(500);
      const count = dials() - original;
      fs.unlinkSync(gate);
      console.log("Secondary Start all disabled:", button.disabled, "SSH server connections:", count);
      assert(button.disabled);
      assert.equal(count, 1);
      const challenge = page => page("[...document.querySelectorAll('button')].some(e => e.textContent.trim() === 'Add and continue')");
      await until("primary host-key verification", () => challenge(main));
      await click("Stop all");
      await until("secondary can restart the rule", () => peer("document.querySelector('[aria-label=\"Start all\"]')?.disabled === false"));
      assert(await challenge(main));
      await click("Start all");
      await until("peer receives its new challenge", () => challenge(peer));
      assert.equal(dials() - original, 2);
      assert(await challenge(main));
      use(main, primary);
      await click("Continue");
      await until("cancelled primary challenge answered", async () => !(await challenge(main)));
      assert(await challenge(peer));
      assert(!listening());
      use(peer, secondary);
      await click("Add and continue");
      await until("only the secondary retry serves a real stream", () => listening() && marker() === "reverse-A");
      use(main, primary);
      await click("Stop all");
      await until("primary stops the secondary retry", () => !listening());
      console.log("The cancelled primary challenge could not approve the secondary retry.");
      return;
    }
    await click("Start B", toggle);
    await click("Add and continue");
    await until("B in the peer", async () => (await banner(local)).includes("tunnel-B"));
    if (testCase === "peer-close" || testCase === "peer-primary-close") {
      function closeWindow(id) {
        // Send the same window-manager close request used by the native fixture.
        exec("/usr/bin/python3", "-c", [
          "import sys",
          "sys.path.insert(0, sys.argv[1])",
          "from native_x11 import X11Window",
          "w = object.__new__(X11Window)",
          "w.window = sys.argv[2]",
          "w.request_close()",
        ].join("\n"), __dirname, id);
      }
      function windows() {
        try {
          return exec("xdotool", "search", "--all", "--onlyvisible", "--pid", pid, "--name", ".*").split(/\s+/);
        } catch {
          return [];
        }
      }
      if (testCase === "peer-primary-close") {
        closeWindow(primary);
        await until("only secondary X11 window remains", () => !windows().includes(primary) && windows().includes(secondary));
        assert(listening() && marker() === "reverse-A" && (await banner(local)).includes("tunnel-B"));
        closeWindow(secondary);
        await until("last X11 window and both listeners released", async () =>
          !windows().includes(secondary) && !listening() && !(await banner(local)));
        console.log("Both routes kept working with only the secondary window open. Exiting released both listeners.");
        return;
      }
      closeWindow(secondary);
      await until("secondary XID removed", () => !windows().includes(secondary));
      assert(listening() && marker() === "reverse-A");
      for (let i = 0; i < 4; i++) {
        await delay(500);
        assert((await banner(local)).includes("tunnel-B"), "B stopped with its initiating window");
      }
      console.log("B stayed reachable after the secondary X11 window closed; A remained active.");
      return;
    }
    await click("Stop B", toggle);
    await until("B is stopped before the main window starts the batch", async () => !(await banner(local)));
    use(main, primary);
    fs.writeFileSync(gate, "hold");
    const start = Date.now();
    await click("Stop all");
    await until("A listener released while its response is held", () => !listening());
    use(peer, secondary);
    await click("Start B after the main batch began", toggle);
    await until("B banner", async () => (await banner(local)).includes("tunnel-B"));
    const elapsed = Date.now() - start;
    assert(elapsed < 4500, "B must start before A can time out");
    console.log("B served its own SSH banner while A's cancellation had been pending for", elapsed, "ms.");
    fs.unlinkSync(gate);
    await until("B listener closed after A", () => !fs.readFileSync("/proc/net/tcp", "utf8")
      .split("\n").slice(1).some(row => {
        const fields = row.trim().split(/\s+/);
        return fields[1]?.endsWith(":" + local.toString(16).toUpperCase()) && fields[3] === "0A";
      }));
    assert(!(await banner(local)));
    console.log("Main Stop all also closed the listener started by the secondary window.");
    return;
  }
  for (let i = 0; i < servers.length; i++) {
    await click("Add and continue");
    await delay(300);
  }
  await until("both original SSH routes delivered their own marker", bothReady);
  await click("Port Forwarding");
  if (process.env.NETCATTY_STOP_CASE === "single") {
    const toggle = "document.querySelector('[data-rule-id=\"rule-0\"] button')";
    await click("Stop A", toggle);
    await until("A released", () => !listening());
    assert((await banner(local)).includes("tunnel-B"));
    fs.writeFileSync(gate, "hold");
    await click("Start A", toggle);
    await until("first SSH reply held while starting", () => fs.existsSync(path.join(path.dirname(gate), "reply-held")));
    const card = "document.querySelector('[data-rule-id=\"rule-0\"]')";
    const center = await main(`(() => {
      const r = ${card}.getBoundingClientRect();
      return [r.x + r.width / 2, r.y + r.height / 2];
    })()`);
    input("mousemove", "--window", xid, ...center.map(Math.floor), "click", 3);
    await click("Stop connecting A", "[...document.querySelectorAll('[role=menuitem]')].find(e=>e.textContent.trim()==='Stop')");
    fs.unlinkSync(gate);
    await until("rule A is startable after cancelling its pending start",
      () => main("document.querySelector('[aria-label=\"Start all\"]')?.disabled === false"));
    assert(!listening());
    assert((await banner(local)).includes("tunnel-B"));
    await click("Start A", toggle);
    await until("A reacquired its original port and B still delivers", bothReady);
    console.log("Stopped A, cancelled its pending SSH start, then restarted A. Both original routes delivered.");
    return;
  }

  fs.writeFileSync(gate, "hold");
  await click("Stop all");
  await until("first OpenSSH server removed its remote listener", () => !listening());
  await delay(150);
  const second = await banner(local);
  console.log("Before A's SSH cancellation acknowledgement, B delivered", JSON.stringify(second));
  assert(second.includes("tunnel-B"), "Stop all stopped B before A's cancellation completed");
  if (process.env.NETCATTY_STOP_CASE === "timeout") {
    await until("B stops after A times out while replies remain withheld", async () => !(await banner(local)));
  }
  fs.unlinkSync(gate);
  await until("both listeners released", async () => !listening() && !(await banner(local)));
  await click("Start all");
  await until("both rules reacquired their own original ports", bothReady);
  console.log("Restarted both routes on their original ports and verified both markers.");
};
