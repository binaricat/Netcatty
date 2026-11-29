"use strict";

const { describe, it } = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const { PassThrough } = require("node:stream");

const {
  buildTermsRVTarget,
  formatWindowsCredentialUsername,
  resolveHelperScriptPath,
  resolvePowerShellExecutable,
  resolveMstscExecutable,
  createWindowsCredentialManager,
} = require("./windowsCredentialManager.cjs");

function createFakePowerShellSpawner({ stdoutJson, exitCode = 0, emitError = null, hang = false } = {}) {
  const calls = [];
  const spawnImpl = (command, args, options) => {
    const child = new EventEmitter();
    child.stdin = new PassThrough();
    child.stdout = new PassThrough();
    child.stderr = new PassThrough();
    child.killed = false;
    child.kill = () => {
      child.killed = true;
    };

    const stdinChunks = [];
    child.stdin.on("data", (chunk) => stdinChunks.push(Buffer.from(chunk)));
    const record = { command, args, options, stdinText: "" };
    calls.push(record);

    child.stdin.on("finish", () => {
      record.stdinText = Buffer.concat(stdinChunks).toString("utf8");
      if (hang) return;
      setImmediate(() => {
        if (emitError) {
          child.emit("error", emitError);
          return;
        }
        if (stdoutJson !== undefined) {
          child.stdout.end(`${typeof stdoutJson === "string" ? stdoutJson : JSON.stringify(stdoutJson)}\r\n`);
        } else {
          child.stdout.end();
        }
        child.emit("close", exitCode);
      });
    });

    return child;
  };
  return { spawnImpl, calls };
}

describe("windowsCredentialManager pure helpers", () => {
  it("buildTermsRVTarget formats default port 3389, non-default ports, tunneled loopback ports, and IPv6", () => {
    assert.equal(buildTermsRVTarget("10.0.0.5"), "TERMSRV/10.0.0.5");
    assert.equal(buildTermsRVTarget("10.0.0.5", 3389), "TERMSRV/10.0.0.5");
    assert.equal(buildTermsRVTarget("rdp.example.com", "3389"), "TERMSRV/rdp.example.com");
    assert.equal(buildTermsRVTarget("10.0.0.5", 3390), "TERMSRV/10.0.0.5:3390");
    assert.equal(buildTermsRVTarget("rdp.example.com", 13389), "TERMSRV/rdp.example.com:13389");
    assert.equal(buildTermsRVTarget("127.0.0.1", 54321), "TERMSRV/127.0.0.1:54321");
    assert.notEqual(buildTermsRVTarget("127.0.0.1", 54321), "TERMSRV/127.0.0.1");
    assert.equal(buildTermsRVTarget("2001:db8::1", 3389), "TERMSRV/[2001:db8::1]");
    assert.equal(buildTermsRVTarget("2001:db8::1", 3390), "TERMSRV/[2001:db8::1]:3390");
    assert.equal(buildTermsRVTarget("[::1]", 54321), "TERMSRV/[::1]:54321");
    assert.equal(buildTermsRVTarget("  "), "");
  });

  it("formatWindowsCredentialUsername keeps DOMAIN\\user, JumpServer user|token, and UPN consistent", () => {
    assert.equal(formatWindowsCredentialUsername("Administrator", ""), "Administrator");
    assert.equal(formatWindowsCredentialUsername("alice", "CORP"), "CORP\\alice");
    assert.equal(formatWindowsCredentialUsername("CORP\\alice", ""), "CORP\\alice");
    assert.equal(formatWindowsCredentialUsername("CORP\\alice", "CORP"), "CORP\\alice");
    assert.equal(formatWindowsCredentialUsername("OLD\\alice", "NEW"), "NEW\\alice");
    assert.equal(formatWindowsCredentialUsername("alice|token-uuid", ""), "alice|token-uuid");
    assert.equal(formatWindowsCredentialUsername("alice@corp.example", ""), "alice@corp.example");
    assert.equal(formatWindowsCredentialUsername("", "CORP"), "");
  });

  it("resolves unpacked script path and Windows executables", () => {
    assert.equal(
      resolveHelperScriptPath("C:\\App\\resources\\app.asar\\electron\\bridges\\windowsCredentialManager.ps1"),
      "C:\\App\\resources\\app.asar.unpacked\\electron\\bridges\\windowsCredentialManager.ps1",
    );
    assert.equal(
      resolveHelperScriptPath("/opt/app/resources/app.asar/electron/bridges/windowsCredentialManager.ps1"),
      "/opt/app/resources/app.asar.unpacked/electron/bridges/windowsCredentialManager.ps1",
    );
    assert.equal(
      resolvePowerShellExecutable({ env: { SystemRoot: "C:\\Windows" } }),
      "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe",
    );
    assert.equal(resolvePowerShellExecutable({ env: {} }), "powershell.exe");
    assert.equal(
      resolveMstscExecutable({ env: { SystemRoot: "C:\\Windows" } }),
      "C:\\Windows\\System32\\mstsc.exe",
    );
    assert.equal(resolveMstscExecutable({ env: {} }), "mstsc.exe");
  });
});

describe("createWindowsCredentialManager", () => {
  it("does not spawn on non-win32 platforms", async () => {
    const { spawnImpl, calls } = createFakePowerShellSpawner({ stdoutJson: { ok: true, exists: false } });
    const manager = createWindowsCredentialManager({
      platform: "darwin",
      spawnImpl,
    });

    const readRes = await manager.read("TERMSRV/10.0.0.5");
    const writeRes = await manager.write({
      target: "TERMSRV/10.0.0.5",
      username: "admin",
      password: "super-secret-password",
    });
    const deleteRes = await manager.delete("TERMSRV/10.0.0.5");

    assert.equal(readRes.ok, false);
    assert.equal(writeRes.ok, false);
    assert.equal(deleteRes.ok, false);
    assert.equal(calls.length, 0);
  });

  it("passes write payload including password only via stdin, never in argv or env", async () => {
    const secret = "S3cr3t$P@ss!\"'\\`word";
    const { spawnImpl, calls } = createFakePowerShellSpawner({ stdoutJson: { ok: true } });
    const manager = createWindowsCredentialManager({
      processImpl: { platform: "win32", env: { SystemRoot: "C:\\Windows" } },
      spawnImpl,
      scriptPath: "C:\\Netcatty\\windowsCredentialManager.ps1",
    });

    const res = await manager.write({
      target: "TERMSRV/10.0.0.5:3390",
      username: "CORP\\alice",
      password: secret,
    });

    assert.deepEqual(res, { ok: true });
    assert.equal(calls.length, 1);
    const call = calls[0];
    assert.equal(call.command, "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    assert.deepEqual(call.args, [
      "-NoProfile",
      "-NonInteractive",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      "C:\\Netcatty\\windowsCredentialManager.ps1",
    ]);
    assert.equal(call.args.join(" ").includes(secret), false);
    assert.equal(JSON.stringify(call.options).includes(secret), false);
    assert.equal(call.options.windowsHide, true);
    assert.deepEqual(JSON.parse(call.stdinText), {
      op: "write",
      target: "TERMSRV/10.0.0.5:3390",
      username: "CORP\\alice",
      password: secret,
    });
  });

  it("handles read, delete, helper errors, and timeouts safely without leaking secrets", async () => {
    const readExists = createFakePowerShellSpawner({ stdoutJson: { ok: true, exists: true } });
    const manager1 = createWindowsCredentialManager({
      platform: "win32",
      spawnImpl: readExists.spawnImpl,
    });
    assert.deepEqual(await manager1.read("TERMSRV/10.0.0.5"), { ok: true, exists: true });

    const delOk = createFakePowerShellSpawner({ stdoutJson: { ok: true, deleted: true } });
    const manager2 = createWindowsCredentialManager({
      platform: "win32",
      spawnImpl: delOk.spawnImpl,
    });
    assert.deepEqual(await manager2.delete("TERMSRV/10.0.0.5"), { ok: true, deleted: true });

    const nonZero = createFakePowerShellSpawner({ exitCode: 1, stdoutJson: { ok: false } });
    const manager3 = createWindowsCredentialManager({
      platform: "win32",
      spawnImpl: nonZero.spawnImpl,
    });
    const secret = "never-leak-me";
    const errRes = await manager3.write({
      target: "TERMSRV/10.0.0.5",
      username: "admin",
      password: secret,
    });
    assert.equal(errRes.ok, false);
    assert.equal(JSON.stringify(errRes).includes(secret), false);

    const timedOut = createFakePowerShellSpawner({ hang: true });
    const manager4 = createWindowsCredentialManager({
      platform: "win32",
      spawnImpl: timedOut.spawnImpl,
      timeoutMs: 25,
    });
    const timeoutRes = await manager4.read("TERMSRV/10.0.0.5");
    assert.equal(timeoutRes.ok, false);
    assert.equal(timeoutRes.error, "timeout");
  });
});
