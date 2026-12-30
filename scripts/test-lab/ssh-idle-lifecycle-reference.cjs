const assert = require("node:assert/strict");
const {
  once
} = require("node:events");
const {
  generateKeyPairSync,
  randomBytes
} = require("node:crypto");
const {
  setTimeout: pause
} = require("node:timers/promises");
module.exports = async function lifecycle({
  launchAgain,
  child,
  main,
  until,
  load
}) {
  const key = "netcatty_ssh_transport_idle_ttl_ms_v1";
  const password = randomBytes(24).toString("hex");
  const live = new Set();
  let authenticated = 0;
  const hostKey = generateKeyPairSync("rsa", {
    modulusLength: 2048
  }).privateKey.export({
    format: "pem",
    type: "pkcs1"
  });
  const ssh = new (load("ssh2").Server)({
    hostKeys: [hostKey]
  }, peer => {
    live.add(peer);
    peer.on("error", () => {}).once("close", () => live.delete(peer)).on("authentication", auth => {
      if (auth.method === "password" && auth.password === password) {
        authenticated++;
        auth.accept();
      } else auth.reject(["password"]);
    }).on("ready", () => peer.on("session", accept => {
      const session = accept();
      session.on("sftp", take => {
        const files = take();
        files.on("REALPATH", (id, _path) => files.name(id, [{
          filename: "/ttl-live",
          longname: "/ttl-live",
          attrs: {
            mode: 0o40755
          }
        }]));
      });
    }));
  });
  ssh.listen(0, "127.0.0.1");
  await once(ssh, "listening");
  const options = {
    hostname: "127.0.0.1",
    port: ssh.address().port,
    username: "peer",
    password,
    authMethod: "password",
    verifyHostKeys: false,
    fileProtocol: "sftp"
  };
  async function openAndPark(main) {
    const id = await main("window.netcatty.openSftp(" + JSON.stringify(options) + ")");
    assert.equal(await main("window.netcatty.realpathSftp(" + JSON.stringify(id) + ",'.')"), "/ttl-live");
    await main("window.netcatty.closeSftp(" + JSON.stringify(id) + ")");
  }
  async function quit(main, child) {
    const gone = once(child, "exit");
    await main("window.netcatty.quitApp(); true").catch(() => {});
    await Promise.race([gone, pause(18000).then(() => {
      throw Error("Electron did not quit");
    })]);
    await until("all SSH sockets closed on actual app quit", () => !live.size);
  }
  try {
    await until("full app Vault", () => main("!!document.querySelector('[data-tab-id=vault]')"));
    // Existing persisted preference; the production renderer installs it on mount.
    await main("localStorage.setItem(" + JSON.stringify(key) + ",'0');location.reload(); true").catch(() => {});
    await until("full app reloaded with saved 0", () => main("!!document.querySelector('[data-tab-id=vault]')&&localStorage.getItem(" + JSON.stringify(key) + ")==='0'"));
    await openAndPark(main);
    await pause(1300);
    assert.equal(live.size, 1);
    await main("localStorage.setItem(" + JSON.stringify(key) + ",'60000'); true");
    await quit(main, child);
    console.log("Real app quit closed its parked SSH after loading Never; authentication count", authenticated);
    const next = await launchAgain();
    await until("restarted Vault", () => next.main("!!document.querySelector('[data-tab-id=vault]')"));
    assert.equal(await next.main("localStorage.getItem(" + JSON.stringify(key) + ")"), "60000");
    await openAndPark(next.main);
    const start = Date.now();
    await pause(58000);
    assert.equal(live.size, 1);
    await until("stored one-minute setting ended parked worker SSH", () => live.size === 0);
    assert.equal(authenticated, 2);
    console.log("Relaunched full app and worker applied the saved 1 min; parked connection closed after", Date.now() - start, "ms");
    await quit(next.main, next.child);
  } finally {
    for (const peer of live) peer.end();
    ssh.close();
  }
};
