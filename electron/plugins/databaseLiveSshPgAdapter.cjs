"use strict";
const fs = require("node:fs");
const net = require("node:net");
const { spawn } = require("node:child_process");
const { createHash } = require("node:crypto");
const { Client } = require("ssh2");
const FIXTURE_ROOT = "/workspace/agent-tools/database/existing-host-probe/fixture";
const PIN = "b9cebvdhVKqAto25HDIEv+hOU6v3LM86OOvQDQLyVe0";
class LiveFixtureError extends Error {
  constructor(code) { super("Live fixture operation failed"); this.code = code; }
}
function loadFixtureCredentials() {
  const read = (file) => {
    const fd = fs.openSync(file, fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW);
    try { const stat = fs.fstatSync(fd); if (!stat.isFile() || stat.size > 16384 || (stat.mode & 0o077)) throw new Error(); return fs.readFileSync(fd, "utf8"); }
    finally { fs.closeSync(fd); }
  };
  // Parse only a literal assignment. Never source a shell file or evaluate expansion.
  const env = read(`${FIXTURE_ROOT}/pg-connect.env`);
  const match = env.match(/^(?:export )?PGPASSWORD=(?:'([^'\r\n]*)'|"([^"$`\\\r\n]*)"|([^\s'"$`\\]+))\s*$/m);
  if (!match) throw new LiveFixtureError("UNAVAILABLE");
  return { privateKey: read(`${FIXTURE_ROOT}/ssh/id_ed25519`), password: match[1] ?? match[2] ?? match[3] };
}
/** Host-only adapter. Constructor injection is for tests, never RPC parameters. */
class LiveSshPgAdapter {
  constructor({ pin = PIN, createClient = () => new Client(), spawnClient = spawn } = {}) {
    this.pin = pin; this.createClient = createClient; this.spawnClient = spawnClient; this.active = 0;
  }
  async open({ privateKey, password, signal, beforeDial }) {
    if (!this.pin) throw new LiveFixtureError("UNKNOWN_HOST_KEY");
    signal.throwIfAborted();
    const ssh = this.createClient(); let server; let child; let key; let pinMatched = false; let pinRejected = false;
    let closed = false; let closePromise; let opened = false; const sockets = new Set(); const listeners = new Set();
    let rejectStage = () => {};
    const close = () => {
      if (closed) return closePromise; closed = true;
      // A closed acknowledgement waits for the PG child and listener to finish,
      // not merely for SIGKILL to be sent. Socket destruction starts immediately.
      const reaped = child && child.exitCode === null && child.signalCode === null
        ? new Promise((resolve) => child.once("close", resolve)) : Promise.resolve();
      const listenerClosed = server ? new Promise((resolve) => server.close(resolve)) : Promise.resolve();
      closePromise = Promise.all([reaped, listenerClosed]).then(() => undefined);
      signal.removeEventListener("abort", abort);
      child?.kill("SIGKILL"); child?.stdin?.destroy(); child?.stdout?.destroy();
      for (const socket of sockets) socket.destroy();
      ssh.destroy(); key?.fill(0);
      if (opened) { opened = false; this.active--; }
      for (const listener of listeners) listener(); listeners.clear();
      return closePromise;
    };
    const fail = (code) => { rejectStage(new LiveFixtureError(code)); close(); };
    const abort = () => fail("CANCELLED");
    const stage = (start) => new Promise((resolve, reject) => {
      rejectStage = reject;
      if (closed || signal.aborted) { reject(new LiveFixtureError("CANCELLED")); return; }
      try { start(resolve, reject); } catch { fail("UNAVAILABLE"); }
    });
    signal.addEventListener("abort", abort, { once: true });
    ssh.on("error", (e) => fail(pinRejected ? "HOST_KEY_MISMATCH" : e.level === "client-authentication" ? "AUTH_FAILED" : "UNAVAILABLE"));
    ssh.on("close", () => fail("UNAVAILABLE"));
    try {
      await beforeDial(); signal.throwIfAborted();
      key = Buffer.from(privateKey); privateKey = undefined;
      await stage((resolve) => {
        ssh.once("ready", resolve);
        ssh.connect({ host: "127.0.0.1", port: 2222, username: "smoketest", privateKey: key, readyTimeout: 5000,
          hostVerifier: (bytes) => {
            pinMatched = createHash("sha256").update(bytes).digest("base64").replace(/=+$/, "") === this.pin;
            pinRejected = !pinMatched; return pinMatched;
          } });
      });
      if (!pinMatched) throw new LiveFixtureError("HOST_KEY_MISMATCH");
      key.fill(0); key = undefined;
      await beforeDial(); signal.throwIfAborted();
      let accepted = false;
      server = net.createServer((socket) => {
        if (closed || accepted) { socket.destroy(); return; }
        accepted = true; sockets.add(socket); socket.on("error", () => fail("UNAVAILABLE"));
        socket.on("close", () => { if (!closed) fail("UNAVAILABLE"); });
        ssh.forwardOut("127.0.0.1", 0, "127.0.0.1", 5432, (error, stream) => {
          if (error || closed) { stream?.destroy(); socket.destroy(); if (!closed) fail("UNAVAILABLE"); return; }
          sockets.add(stream); stream.on("error", () => fail("UNAVAILABLE"));
          stream.on("close", () => { if (!closed) fail("UNAVAILABLE"); }); socket.pipe(stream).pipe(socket);
        });
      });
      server.on("error", () => fail("UNAVAILABLE"));
      await stage((resolve) => server.listen(0, "127.0.0.1", resolve));
      await stage((resolve) => {
        child = this.spawnClient(`${FIXTURE_ROOT}/pg/pgsql/bin/psql`, ["-X", "-w", "-h", "127.0.0.1", "-p", String(server.address().port), "-U", "nc_db_probe", "-d", "nc_probe", "-At", "-v", "ON_ERROR_STOP=1"], {
          env: { PATH: "/usr/bin:/bin", PGPASSWORD: password, PGCONNECT_TIMEOUT: "5", PGSSLMODE: "disable", PGOPTIONS: "-c statement_timeout=5000" },
          stdio: ["pipe", "pipe", "ignore"],
        });
        password = undefined;
        child.on("error", () => fail("UNAVAILABLE")); child.on("exit", () => fail(opened ? "UNAVAILABLE" : "AUTH_FAILED"));
        child.stdin.on("error", () => fail("UNAVAILABLE"));
        let output = "";
        child.stdout.on("data", (bytes) => {
          output += bytes.toString();
          if (output.length > 128) { fail("UNAVAILABLE"); return; }
          if (output === "1\nNETCATTY_PROBE_DONE\n") resolve();
        });
        child.stdin.write("SELECT 1;\n\\echo NETCATTY_PROBE_DONE\n");
      });
      signal.throwIfAborted(); if (closed) throw new LiveFixtureError("UNAVAILABLE");
      opened = true; this.active++;
      return { close, isAlive: () => !closed, onClose: (listener) => { if (closed) listener(); else listeners.add(listener); } };
    } catch (error) { await close(); throw error; }
    finally { privateKey = undefined; password = undefined; key?.fill(0); }
  }
}
module.exports = { LiveSshPgAdapter, LiveFixtureError, loadFixtureCredentials, PIN };
