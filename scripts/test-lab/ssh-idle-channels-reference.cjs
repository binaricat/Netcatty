// Exercise the release Terminal, SFTP and port-forward IPC against actual loopback SSH.
const assert = require("node:assert/strict");
const net = require("node:net");
const {
  setTimeout: delay
} = require("node:timers/promises");
module.exports = async function verify({
  listen,
  makeWindow,
  until,
  requests,
  channels,
  sessions,
  servers,
  load,
  registrar,
  deps,
  retry
}) {
  const pool = load("./electron/bridges/sshConnectionPool.cjs");
  const files = load("./electron/bridges/sftpBridge.cjs");
  files.init({
    ...deps,
    sftpClients: new Map()
  });
  files.registerHandlers(registrar);
  load("./electron/bridges/portForwardingBridge.cjs").registerHandlers(registrar);
  const livePeers = new Map();
  const bindRequests = [];
  let rejectSftpOn;
  let rejectNextBind = false;
  let nextConnection = 0;
  let echoPort;
  const port = await listen("ssh", null, {
    onClient(client, connection) {
      nextConnection++;
      livePeers.set(connection, client);
      client.once("close", () => livePeers.delete(connection));
      client.on("request", (accept, reject, name, info) => {
        if (name === "tcpip-forward") {
          bindRequests.push(connection);
          if (rejectNextBind) {
            rejectNextBind = false;
            reject?.();
            return;
          }
          if (info.bindPort) accept?.();else accept?.(41001);
        } else if (name === "cancel-tcpip-forward") accept?.();
      });
      client.on("tcpip", (take, reject, info) => {
        if (!echoPort || info.destIP !== "127.0.0.1" || info.destPort !== echoPort) return reject();
        const socket = net.connect(echoPort, "127.0.0.1", () => {
          const ch = take();
          ch.pipe(socket).pipe(ch);
        });
        socket.on("error", () => socket.destroy());
      });
    },
    onSession(session, connection) {
      session.on("sftp", (take, reject) => {
        if (rejectSftpOn === connection) {
          reject();
          return;
        }
        const sftp = take();
        sftp.on("REALPATH", (id, _path) => sftp.name(id, [{
          filename: "/fixture-" + connection,
          longname: "/fixture-" + connection,
          attrs: {
            mode: 0o40755
          }
        }]));
        sftp.on("STAT", (id, _path) => sftp.attrs(id, {
          mode: 0o40755,
          size: 0
        }));
      });
    }
  });
  const win = await makeWindow(new URLSearchParams({
    protocol: "ssh",
    ports: JSON.stringify([port, port])
  }).toString());
  try {
    const read = expr => win.webContents.executeJavaScript(expr);
    pool.setDefaultTransportIdleTtlMs(0);
    await read("window.setup.open()");
    await until("terminal 1 startup command", () => channels[0]?.text.includes("ORIGINAL"));
    const [sessionId, transportId] = [requests[0].sessionId, sessions.get(requests[0].sessionId).connRef.id];
    assert.equal(requests[0].reuseTransport, false);
    await read("window.netcatty.closeSession(" + JSON.stringify(sessionId) + ")");
    await until("released original terminal lease", () => pool.findTransportById(transportId)?.state === "idle");
    await delay(2000);
    assert.equal(livePeers.size, 1);
    const {
      owner,
      sessionId: unused,
      reuseTransport,
      sourceSessionId,
      ...endpoint
    } = requests[0];
    if (retry) {
      const hold = net.createServer();
      await new Promise(resolve => hold.listen(0, "127.0.0.1", resolve));
      const forwardOpts = {
        ...endpoint,
        ruleId: "retry-rule",
        tunnelId: "retry-forward",
        type: "local",
        localPort: hold.address().port,
        bindAddress: "127.0.0.1",
        remoteHost: "127.0.0.1",
        remotePort: 22,
        reuseTransport: true
      };
      const busy = await read("window.netcatty.startPortForward(" + JSON.stringify(forwardOpts) + ")");
      assert(!busy.success);
      assert.equal(nextConnection, 1);
      await new Promise(resolve => hold.close(resolve));
      console.log("Occupied local listen port did not trigger a fresh SSH authentication");
      rejectSftpOn = channels[0].connection;
      const file = await read("window.netcatty.openSftp(" + JSON.stringify({
        ...endpoint,
        fileProtocol: "sftp"
      }) + ")");
      assert.equal(await read("window.netcatty.realpathSftp(" + JSON.stringify(file) + ",'.')"), "/fixture-2");
      assert.equal(nextConnection, 2);
      await read("window.netcatty.closeSftp(" + JSON.stringify(file) + ")");
      console.log("Rejected SFTP subsystem on warm TCP triggered one fresh SSH; REALPATH succeeded there");
      rejectNextBind = true;
      const rule = {
        ...forwardOpts,
        tunnelId: "retry-remote",
        type: "remote",
        localPort: 44003,
        remotePort: 44004
      };
      const remote = await read("window.netcatty.startPortForward(" + JSON.stringify(rule) + ")");
      assert(remote.success, remote.error);
      assert.equal(bindRequests.length, 2);
      assert.equal(bindRequests[1], 3);
      assert.equal(nextConnection, 3);
      await read("window.netcatty.stopPortForward('retry-remote')");
      console.log("Rejected remote forward on warm SSH triggered one fresh authentication; retry bind and Stop succeeded");
      return;
    }
    const fileId = await read("window.netcatty.openSftp(" + JSON.stringify({
      ...endpoint,
      fileProtocol: "sftp"
    }) + ")");
    const remotePath = await read("window.netcatty.realpathSftp(" + JSON.stringify(fileId) + ",'.')");
    assert.equal(remotePath, "/fixture-" + channels[0].connection);
    assert.equal(livePeers.size, 1);
    console.log("SFTP browse borrowed the already parked terminal TCP without authenticating; realpath", remotePath);
    const echo = net.createServer(socket => socket.pipe(socket));
    await new Promise(resolve => echo.listen(0, "127.0.0.1", resolve));
    servers.push(echo);
    echoPort = echo.address().port;
    const reserve = net.createServer();
    await new Promise(resolve => reserve.listen(0, "127.0.0.1", resolve));
    const localPort = reserve.address().port;
    await new Promise(resolve => reserve.close(resolve));
    const tunnelId = "ttl-local-tunnel";
    const forward = await read("window.netcatty.startPortForward(" + JSON.stringify({
      ...endpoint,
      ruleId: "ttl-local-rule",
      tunnelId,
      type: "local",
      localPort,
      bindAddress: "127.0.0.1",
      remoteHost: "127.0.0.1",
      remotePort: echoPort,
      reuseTransport: true
    }) + ")");
    assert(forward.success, forward.error);
    assert.equal(livePeers.size, 1);
    async function exchange(marker) {
      const text = await new Promise((resolve, reject) => {
        const sock = net.connect(localPort, "127.0.0.1", () => sock.write(marker));
        const chunks = [];
        sock.on("error", reject);
        sock.setTimeout(4000, () => sock.destroy(Error("forward stalled")));
        sock.on("data", chunk => {
          chunks.push(chunk);
          const data = Buffer.concat(chunks).toString();
          if (data.length >= marker.length) {
            sock.destroy();
            resolve(data);
          }
        });
      });
      assert.equal(text, marker);
    }
    await exchange("while SFTP and port forward share the SSH");
    await read("window.netcatty.closeSftp(" + JSON.stringify(fileId) + ")");
    await exchange("after SFTP released its channel");
    assert.equal(livePeers.size, 1);
    await read("window.netcatty.stopPortForward(" + JSON.stringify(tunnelId) + ")");
    console.log("SFTP and port-forward shared one actual SSH; forwarded TCP echo survived SFTP close");
    await until("SFTP browse returned its own lease", () => pool.findTransportById(transportId)?.state === "idle");
    await read("window.setup.open()");
    await until("terminal 2 startup command", () => channels[1]?.text.includes("ORIGINAL"));
    assert.equal(requests[1].reuseTransport, false);
    assert.equal(livePeers.size, 2);
    assert.notEqual(channels[0].connection, channels[1].connection);
    console.log("Real Electron renderer/SSH close left its original transport parked; ordinary second open authenticated afresh with both TCP sockets alive");
  } finally {
    pool.discardAllTransports();
    win.destroy();
  }
};
