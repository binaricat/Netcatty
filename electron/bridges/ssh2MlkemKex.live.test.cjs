"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const { execFileSync, spawn } = require("node:child_process");
const { Client, Server, utils } = require("ssh2");
const { mlkem768Supported } = require("ssh2/lib/protocol/constants.js");
const { buildAlgorithms } = require("./sshAlgorithms.cjs");
const { createManagedTempDirectory } = require("./tempDirBridge.cjs");

const MLKEM_KEX = "mlkem768x25519-sha256";
const SSHD_PATH = process.platform === "win32"
  ? path.join(process.env.SystemRoot || "C:\\Windows", "System32", "OpenSSH", "sshd.exe")
  : "/usr/sbin/sshd";

function detectOpenSshMlkemSkip() {
  if (!mlkem768Supported) {
    return "runtime crypto lacks native ml-kem-768 support";
  }
  try {
    const kexList = execFileSync("ssh", ["-Q", "kex"], { encoding: "utf8" });
    if (!kexList.split(/\r?\n/).includes(MLKEM_KEX)) {
      return `local OpenSSH does not support ${MLKEM_KEX}`;
    }
  } catch (error) {
    if (error.code === "ENOENT") return "OpenSSH client unavailable";
    throw error;
  }
  return false;
}

const openSshSkip = detectOpenSshMlkemSkip();

function findFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.once("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      const { port } = srv.address();
      srv.close(() => resolve(port));
    });
  });
}

async function waitForPort(port, getLog) {
  const deadline = Date.now() + 5000;
  while (Date.now() < deadline) {
    const ok = await new Promise((resolve) => {
      const sock = net.connect(port, "127.0.0.1", () => {
        sock.destroy();
        resolve(true);
      });
      sock.once("error", () => resolve(false));
    });
    if (ok) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error(`sshd failed to listen on 127.0.0.1:${port}:\n${getLog()}`);
}

test("live OpenSSH sshd PQC-only (mlkem768x25519-sha256) interop, exec, and rekey", {
  skip: openSshSkip || (!fs.existsSync(SSHD_PATH) && "OpenSSH server unavailable"),
  timeout: 30000,
}, async (t) => {
  const workspace = createManagedTempDirectory("ssh-interop");
  let sshd;
  t.after(async () => {
    sshd?.kill();
    await workspace.dispose();
  });
  const dir = workspace.path;
  const hostKey = path.join(dir, "ssh_host_ed25519_key");
  const userKey = path.join(dir, "id_ed25519");
  const authKeys = path.join(dir, "authorized_keys");
  const cfgPath = path.join(dir, "sshd_config");
  const port = await findFreePort();

  execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", hostKey]);
  execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", userKey]);
  fs.copyFileSync(`${userKey}.pub`, authKeys);
  fs.chmodSync(authKeys, 0o600);
  fs.writeFileSync(cfgPath, [
    `Port ${port}`,
    "ListenAddress 127.0.0.1",
    `HostKey "${hostKey}"`,
    `AuthorizedKeysFile "${authKeys}"`,
    `KexAlgorithms ${MLKEM_KEX}`,
    "PubkeyAuthentication yes",
    "PasswordAuthentication no",
    "KbdInteractiveAuthentication no",
    ...(process.platform === "win32" ? [] : ["UsePAM no"]),
    "StrictModes no",
    "PidFile none",
  ].join("\n") + "\n");

  sshd = spawn(SSHD_PATH, ["-D", "-e", "-f", cfgPath], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  let sshdStderr = "";
  sshd.stderr.on("data", (d) => { sshdStderr += d.toString("utf8"); });

  await waitForPort(port, () => sshdStderr);

  const username = os.userInfo().username;
  const privateKey = fs.readFileSync(userKey);

  // Exercise default negotiation and explicit selection.
  for (let i = 1; i <= 8; i += 1) {
    const algorithms = i <= 4
      ? buildAlgorithms(false)
      : buildAlgorithms(false, { algorithmOverrides: { kex: [MLKEM_KEX] } });

    await new Promise((resolve, reject) => {
      const conn = new Client();
      const handshakes = [];
      conn.on("handshake", (info) => handshakes.push(info.kex));
      conn.once("error", reject);

      const execCmd = (cmd) => new Promise((res, rej) => {
        conn.exec(cmd, (err, stream) => {
          if (err) return rej(err);
          let out = "";
          stream.on("data", (d) => { out += d.toString("utf8"); });
          stream.on("close", (code) => {
            if (code !== 0) return rej(new Error(`command ${cmd} exited with ${code}`));
            res(out.trim());
          });
        });
      });

      conn.once("ready", async () => {
        try {
          assert.equal(await execCmd("echo PQC_OK"), "PQC_OK");
          assert.equal(handshakes[0], MLKEM_KEX);

          if (i === 1) {
            await new Promise((res, rej) => {
              conn.once("error", rej);
              conn.once("handshake", () => res());
              conn._protocol.rekey();
            });
            assert.equal(handshakes[1], MLKEM_KEX);
            assert.equal(await execCmd("echo REKEY_OK"), "REKEY_OK");
          }

          conn.end();
          resolve();
        } catch (err) {
          conn.end();
          reject(err);
        }
      });

      conn.connect({
        host: "127.0.0.1",
        port,
        username,
        privateKey,
        algorithms,
      });
    });
  }
});

test("live OpenSSH ssh client connects to ssh2 Server using mlkem768x25519-sha256 only", {
  skip: openSshSkip,
  timeout: 15000,
}, async (t) => {
  const { privateKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
  const hostKeyPem = privateKey.export({ type: "pkcs1", format: "pem" });
  let negotiatedKex;

  const server = new Server({
    hostKeys: [hostKeyPem],
    algorithms: { kex: [MLKEM_KEX] },
  }, (client) => {
    client.on("error", () => {});
    client.on("handshake", (info) => { negotiatedKex = info.kex; });
    client.on("authentication", (ctx) => ctx.accept());
    client.on("ready", () => {
      client.on("session", (accept) => {
        const session = accept();
        session.on("exec", (acceptExec) => {
          const stream = acceptExec();
          stream.write("OPENSSH_CLIENT_PQC_OK\n");
          stream.exit(0);
          stream.end();
        });
      });
    });
  });
  t.after(() => server.close());

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });

  const workspace = createManagedTempDirectory("ssh-client");
  t.after(() => workspace.dispose());
  const knownHosts = path.join(workspace.path, "known_hosts");
  const publicKey = utils.parseKey(hostKeyPem).getPublicSSH().toString("base64");
  fs.writeFileSync(knownHosts, `[127.0.0.1]:${server.address().port} ssh-rsa ${publicKey}\n`);
  const { code, stdout, stderr } = await new Promise((resolve, reject) => {
    const proc = spawn("ssh", [
      "-F", "none",
      "-o", "IdentityAgent=none",
      "-o", "StrictHostKeyChecking=yes",
      "-o", `UserKnownHostsFile="${knownHosts.replaceAll("\\", "/")}"`,
      "-o", `KexAlgorithms=${MLKEM_KEX}`,
      "-o", "BatchMode=yes",
      "-o", "PreferredAuthentications=none",
      "-p", String(server.address().port),
      "netcatty@127.0.0.1",
      "check",
    ], { stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    let err = "";
    proc.stdout.on("data", (d) => { out += d.toString("utf8"); });
    proc.stderr.on("data", (d) => { err += d.toString("utf8"); });
    proc.once("error", reject);
    proc.once("close", (exitCode) => resolve({ code: exitCode, stdout: out, stderr: err }));
  });

  assert.equal(code, 0, stderr);
  assert.equal(stdout.trim(), "OPENSSH_CLIENT_PQC_OK");
  assert.equal(negotiatedKex, MLKEM_KEX);
});
