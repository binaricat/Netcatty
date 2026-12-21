const test = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const { createSessionOpsApi, decodeLsofFileName } = require("./sessionOps.cjs");
const { optionsForPeerSingleChannel } = require("../../../domain/singleChannelSshBanner.shared.cjs");

function quoteShellArg(value) {
  return "'" + String(value).replace(/'/g, "'\\''") + "'";
}

test('session metadata exposes runtime single-channel restrictions without opening exec', async () => {
  let execCount = 0;
  const api = makeApi({ singleChannelSsh: true, remoteSshVersion: 'OpenSSH_9.6',
    conn: { exec() { execCount++; } } });
  assert.deepEqual(await api.getSessionRemoteInfo(null, { sessionId: 'session-1' }), {
    success: true, singleChannelSsh: true, remoteSshVersion: 'OpenSSH_9.6',
  });
  assert.equal(execCount, 0);
});

function makePwdStream(cwd, loginPid) {
  const stream = new EventEmitter();
  stream.stderr = new EventEmitter();
  stream.close = () => {};
  setImmediate(() => {
    stream.emit("data", Buffer.from(`${cwd}\n`));
    stream.stderr.emit("data", Buffer.from(`NETCATTY_LOGIN_PID=${loginPid}\n`));
    stream.emit("close", 0);
  });
  return stream;
}

function makeApi(session, siblingSessions = [], overrides = {}) {
  const sessions = overrides.sessions || new Map([
    ["session-1", session],
    ...siblingSessions,
  ]);
  return createSessionOpsApi({
    sessions,
    setTimeout: overrides.setTimeout || setTimeout,
    clearTimeout: overrides.clearTimeout || clearTimeout,
    quoteShellArg: overrides.quoteShellArg || quoteShellArg,
    log: () => {},
  });
}

test("getSessionPwd reads a local PTY cwd without an SSH connection", { skip: process.platform !== "linux" }, async () => {
  const api = makeApi({
    protocol: "local",
    type: "local",
    proc: { pid: process.pid },
  });

  const result = await api.getSessionPwd(null, {
    sessionId: "session-1",
    allowHomeFallback: false,
  });

  assert.equal(result.success, true);
  assert.equal(result.cwd, fs.realpathSync(process.cwd()));
});

test("getSessionPwd does not require an SSH connection for a local session", async () => {
  const api = makeApi({ protocol: "local", type: "local" });

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.equal(result.error, "Local session has no process");
});

test("shared terminal cwd probe refuses to guess without a shell pid", async () => {
  let execCalls = 0;
  const connRef = { count: 2 };
  const api = makeApi({
    connRef,
    stream: {},
    conn: {
      exec() { execCalls += 1; },
    },
  }, [["session-2", { connRef, stream: {} }]]);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.match(result.error, /ambiguous/);
  assert.equal(execCalls, 0);
});

test("shared terminal cwd probe targets the shell pid assigned to that tab", async () => {
  let command = "";
  const session = {
    shellPid: "4242",
    connRef: { count: 2 },
    stream: {},
    conn: {
      exec(nextCommand, callback) {
        command = nextCommand;
        callback(null, makePwdStream("/srv/copied-tab", "4242"));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: true, cwd: "/srv/copied-tab" });
  assert.match(command, /TARGET_LOGIN=4242/);
  assert.ok(command.includes("sub(/^.*\\//"));
  assert.ok(command.includes("$3 !~ /^\\?+$/"));
  assert.match(command, /LC_ALL=C lsof/);
  assert.equal(session.shellPid, "4242");
});

test("lsof cwd output decodes UTF-8 bytes and escaped control characters", () => {
  assert.equal(
    decodeLsofFileName("/tmp/\\xe4\\xb8\\xad\\xe6\\x96\\x87"),
    "/tmp/中文",
  );
  assert.equal(decodeLsofFileName("/tmp/line1\\nline2\\\\tail"), "/tmp/line1\nline2\\tail");
  assert.equal(decodeLsofFileName("/tmp/bad\\xQZ"), null);
  assert.equal(decodeLsofFileName("/tmp/control-^G-name"), null);
});

test("macOS ps shell names and multi-character no-tty markers classify correctly", () => {
  const awk = String.raw`
    function isshell(c) { sub(/^.*\//, "", c); sub(/^-/, "", c); return c ~ /^(ba|z|fi|k|da|a|c|tc)?sh$/ }
    isshell($4) { print $1, ($3 !~ /^\?+$/ ? "tty" : "no-tty") }
  `;
  const { spawnSync } = require("node:child_process");
  const result = spawnSync("awk", [awk], {
    input: "4242 100 ttys001 /bin/zsh\n4243 100 ?? /bin/sh\n",
    encoding: "utf8",
  });

  assert.equal(result.status, 0);
  assert.equal(result.stdout, "4242 tty\n4243 no-tty\n");
});

test("session cwd probe decodes the marked lsof pathname", async () => {
  const session = {
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(_command, callback) {
        callback(null, makePwdStream(
          "NETCATTY_LSOF_CWD=/srv/\\xe4\\xb8\\xad\\xe6\\x96\\x87",
          "4242",
        ));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: true, cwd: "/srv/中文" });
});

async function assertLsofCwdFallback(t, remoteSshVersion) {
  let script;
  const api = makeApi({
    remoteSshVersion,
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(_command, callback) {
        callback(null, makePwdStream("/srv/app", "4242"));
      },
    },
  }, [], {
    quoteShellArg(value) {
      if (value.startsWith("SELF=")) script = value;
      return quoteShellArg(value);
    },
  });
  await api.getSessionPwd(null, { sessionId: "session-1" });
  const helper = script.match(/    read_shell_cwd\(\) \{[\s\S]*?\n    \}/)?.[0];
  assert.ok(helper, "exercise the actual remote cwd helper");
  const { spawnSync } = require("node:child_process");
  const fixtureRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-lsof-cwd-"));
  t.after(() => fs.rmSync(fixtureRoot, { recursive: true, force: true }));
  const realParenthesizedPath = path.join(fixtureRoot, "release (owner: alice)");
  const realDiagnosticShapedPath = path.join(fixtureRoot, "job (stat: ready)");
  const realErrorShapedPath = path.join(fixtureRoot, "job (readlink: Permission denied)");
  const realUnicodePath = path.join(fixtureRoot, "中文 (owner: alice)");
  fs.mkdirSync(realParenthesizedPath);
  fs.mkdirSync(realDiagnosticShapedPath);
  fs.mkdirSync(realErrorShapedPath);
  fs.mkdirSync(realUnicodePath);
  for (const [output, expected] of [
    ["p4242\nfcwd\ntunknown\nn/proc/4242/cwd (readlink: Permission denied)\n", null],
    ["p4242\nfcwd\ntunknown\nn/proc/4242/cwd (readlink: No such file or directory)\n", null],
    // AL2023: lsof reports the VDIR type from the fd but annotates the name
    // when the login user cannot readlink a root-owned shell's cwd (#3493).
    ["p683339\nfcwd\ntVDIR\nn/proc/683339/cwd (readlink: Permission denied)\n", null],
    ["p4242\nfcwd\ntDIR\nn/proc/4242/cwd (readlink: Permission denied)\n", null],
    ["p4242\nfcwd\ntDIR\nn/proc/4242/cwd (readlink: No such file or directory)\n", null],
    ["p4242\nfcwd\ntDIR\nn/proc/4242/cwd (stat: Operation not permitted)\n", null],
    ["p4242\nfcwd\ntDIR\nn/srv/app (stat: Operation not permitted)\n", null],
    ["p4242\nfcwd\ntDIR\nn/srv/app (readlink: Permission denied)\n", null],
    ["p4242\nfcwd\nn/proc/4242/cwd\n", null],
    ["p4242\nfcwd\ntDIR\nn/srv/app\n", "/srv/app"],
    ["p4242\nfcwd\ntVDIR\nn/usr/home/alice\n", "/usr/home/alice"],
    ["p4242\nfcwd\ntDIR\nn/srv/backup (old)\n", "/srv/backup (old)"],
    ["p4242\nfcwd\ntDIR\nn" + realParenthesizedPath + "\n", realParenthesizedPath],
    ["p4242\nfcwd\ntDIR\nn" + realDiagnosticShapedPath + "\n", realDiagnosticShapedPath],
    ["p4242\nfcwd\ntDIR\nn" + realErrorShapedPath + "\n", realErrorShapedPath],
    ["p4242\nfcwd\ntDIR\nn" + realUnicodePath.replace("中文", "\\xe4\\xb8\\xad\\xe6\\x96\\x87") + "\n", realUnicodePath.replace("中文", "\\xe4\\xb8\\xad\\xe6\\x96\\x87")],
    ["p4242\nfcwd\ntDIR\nn/tmp/\\xe4\\xb8\\xad\\xe6\\x96\\x87\n", "/tmp/\\xe4\\xb8\\xad\\xe6\\x96\\x87"],
  ]) {
    const result = spawnSync("sh", ["-c", `
      readlink() { return 1; }
      lsof() { printf '%s' "$LSOF_TEST_OUTPUT"; }
      ${helper}
      read_shell_cwd 4242
    `], { encoding: "utf8", env: { ...process.env, LSOF_TEST_OUTPUT: output } });
    assert.equal(result.status, expected === null ? 1 : 0, `${output}\n${result.stderr}`);
    assert.equal(result.stdout, expected === null ? "" : `NETCATTY_LSOF_CWD=${expected}\n`, output);
  }
}

for (const remoteSshVersion of ["OpenSSH_9.6", "dropbear"]) {
  test(`lsof cwd fallback accepts only directories on ${remoteSshVersion} (#3237, #3493)`,
    (t) => assertLsofCwdFallback(t, remoteSshVersion));
}

test("session cwd probe closes a remote command that exceeds its timeout", async () => {
  const stream = new EventEmitter();
  stream.stderr = new EventEmitter();
  let closed = false;
  stream.close = () => { closed = true; };
  const session = {
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: { exec(_command, callback) { callback(null, stream); } },
  };
  const api = makeApi(session, [], {
    setTimeout(callback) { setImmediate(callback); return 1; },
    clearTimeout() {},
  });

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: false, error: "Timeout getting pwd" });
  assert.equal(closed, true);
});

test("session cwd probe honors a caller-provided timeout budget", async () => {
  const timeouts = [];
  const session = {
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(_command, callback) {
        callback(null, makePwdStream("/srv/project", "4242"));
      },
    },
  };
  const api = makeApi(session, [], {
    setTimeout(callback, timeoutMs) {
      timeouts.push(timeoutMs);
      return setTimeout(callback, timeoutMs);
    },
  });

  const result = await api.getSessionPwd(null, { sessionId: "session-1", timeoutMs: 1234 });

  assert.deepEqual(result, { success: true, cwd: "/srv/project" });
  assert.ok(timeouts.includes(1234));
});

test("session cwd probe closes a stream returned after its timeout", async () => {
  const stream = new EventEmitter();
  stream.stderr = new EventEmitter();
  let closed = false;
  stream.close = () => { closed = true; };
  const session = {
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: { exec(_command, callback) { setImmediate(() => callback(null, stream)); } },
  };
  const api = makeApi(session, [], {
    setTimeout(callback) { setImmediate(callback); return 1; },
    clearTimeout() {},
  });

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });
  await new Promise((resolve) => setImmediate(resolve));

  assert.deepEqual(result, { success: false, error: "Timeout getting pwd" });
  assert.equal(closed, true);
});

test("an unshared terminal remembers the shell pid discovered by its cwd probe", async () => {
  const session = {
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(_command, callback) {
        callback(null, makePwdStream("/home/alice/project", "3131"));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: true, cwd: "/home/alice/project" });
  assert.equal(session.shellPid, "3131");
});

test("cwd probe forces POSIX sh, captures sshd PPID, and keeps the watchdog", async () => {
  let command = "";
  const session = {
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(nextCommand, callback) {
        command = nextCommand;
        callback(null, makePwdStream("/home/alice/project", "3131"));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: true, cwd: "/home/alice/project" });
  assert.ok(command.startsWith("exec sh -c "), command.slice(0, 80));
  assert.ok(command.includes("export NC_SSHD_PPID=$PPID"));
  assert.ok(command.includes("( sleep 5 &&"), "cwd watchdog bound must match the 5s default timeout");
  assert.ok(command.includes('kill -9 $nc_tree "$$"'));
  assert.ok(command.includes(") </dev/null >/dev/null 2>&1 & nc_watchdog_pid=$!"));
  assert.ok(command.includes('kill -9 $nc_kids "$nc_watchdog_pid"'));
  assert.ok(command.includes('find_login_shell "${NC_SSHD_PPID:-$PPID}"'));
  assert.ok(command.includes('ps -e -o pid= -o ppid= -o "$1=" -o comm='));
  assert.match(command, /process_table tty/);
  assert.match(command, /process_table stat/);
  assert.equal(command.includes("pid=,"), false);
});

test("immediate parked reconnect does not guess cwd from an exiting shell", async () => {
  let execCalls = 0;
  const session = {
    blockUntargetedCwdProbe: true,
    connRef: { count: 1 },
    stream: {},
    conn: { exec() { execCalls += 1; } },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.equal(execCalls, 0);
  assert.equal(session.shellPid, undefined);
});

test("parked reconnect recovers cwd only after the new shell is unambiguous", async () => {
  let scan = ["111", "222", "333"];
  let scanCalls = 0;
  let targetedPwdCalls = 0;
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(command, callback) {
        if (command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          scanCalls += 1;
          const stream = new EventEmitter();
          stream.stderr = new EventEmitter();
          stream.close = () => {};
          callback(null, stream);
          setImmediate(() => {
            stream.emit("data", Buffer.from(`${scan.join("\n")}\n__NETCATTY_SHELL_SCAN_COMPLETE__\n`));
            stream.emit("close", 0);
          });
          return;
        }
        targetedPwdCalls += 1;
        assert.match(command, /TARGET_LOGIN=222/);
        callback(null, makePwdStream("/new/cwd", "222"));
      },
    },
  };
  const api = makeApi(session);

  const ambiguous = await api.getSessionPwd(null, {
    sessionId: "session-1",
  });
  assert.equal(ambiguous.success, false);
  assert.equal(session.shellPid, undefined);
  assert.equal(targetedPwdCalls, 0);

  scan = ["222"];
  const withoutAnotherCommand = await api.getSessionPwd(null, {
    sessionId: "session-1",
  });
  assert.equal(withoutAnotherCommand.success, false);
  assert.equal(scanCalls, 1, "an ambiguous attempt consumes its command/output signal");
  // A failed/ambiguous attempt consumes the command/output signal. A later
  // real command can safely authorize one new uniqueness check.
  session.allowCwdRecovery = true;
  const recovered = await api.getSessionPwd(null, {
    sessionId: "session-1",
  });
  assert.deepEqual(recovered, { success: true, cwd: "/new/cwd" });
  assert.equal(session.shellPid, "222");
  assert.equal(session.blockUntargetedCwdProbe, false);
  assert.equal(targetedPwdCalls, 1);
  assert.equal(scanCalls, 2);
});

test("parked reconnect never binds a scan that only sees the old shell", async () => {
  let targetedPwdCalls = 0;
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(command, callback) {
        if (!command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          targetedPwdCalls += 1;
          return;
        }
        const stream = new EventEmitter();
        stream.stderr = new EventEmitter();
        stream.close = () => {};
        callback(null, stream);
        setImmediate(() => {
          stream.emit("data", Buffer.from("111\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
          stream.emit("close", 0);
        });
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.equal(session.shellPid, undefined);
  assert.equal(targetedPwdCalls, 0);
});

test("parked reconnect with an unknown old shell remains fail closed", async () => {
  let execCalls = 0;
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: [], hasUnknownOldShell: true },
    connRef: { count: 1 },
    stream: {},
    conn: { exec() { execCalls += 1; } },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.equal(execCalls, 0);
  assert.equal(session.shellPid, undefined);
});

test("parked reconnect does not scan while another terminal shares the transport", async () => {
  let execCalls = 0;
  const connRef = { count: 2, shellCloseGeneration: 0 };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn: { exec() { execCalls += 1; } },
  };
  const api = makeApi(session, [["session-2", { connRef, stream: {} }]]);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.equal(execCalls, 0);
  assert.equal(session.shellPid, undefined);
});

test("a shell close during recovery invalidates the PID scan result", async () => {
  let scanStream;
  let targetedPwdCalls = 0;
  const connRef = {
    count: 1,
    shellCloseGeneration: 0,
    closedShellPids: new Set(),
    closedShellPidUnknown: false,
  };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn: {
      exec(command, callback) {
        if (!command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          targetedPwdCalls += 1;
          return;
        }
        scanStream = new EventEmitter();
        scanStream.stderr = new EventEmitter();
        scanStream.close = () => {};
        callback(null, scanStream);
      },
    },
  };
  const api = makeApi(session);

  const pending = api.getSessionPwd(null, { sessionId: "session-1" });
  connRef.shellCloseGeneration += 1;
  connRef.closedShellPids.add("333");
  scanStream.emit("data", Buffer.from("333\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
  scanStream.emit("close", 0);
  const result = await pending;

  assert.equal(result.success, false);
  assert.equal(targetedPwdCalls, 0);
  assert.equal(session.shellPid, undefined);
});

test("concurrent cwd recovery uses one scan and one targeted probe", async () => {
  let scanCalls = 0;
  let targetedPwdCalls = 0;
  const connRef = { count: 1, shellCloseGeneration: 0 };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn: {
      exec(command, callback) {
        if (command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          scanCalls += 1;
          const stream = new EventEmitter();
          stream.stderr = new EventEmitter();
          stream.close = () => {};
          callback(null, stream);
          setImmediate(() => {
            stream.emit("data", Buffer.from("222\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
            stream.emit("close", 0);
          });
          return;
        }
        targetedPwdCalls += 1;
        callback(null, makePwdStream("/new/cwd", "222"));
      },
    },
  };
  const api = makeApi(session);

  const [left, right] = await Promise.all([
    api.getSessionPwd(null, { sessionId: "session-1" }),
    api.getSessionPwd(null, { sessionId: "session-1" }),
  ]);

  assert.deepEqual(left, { success: true, cwd: "/new/cwd" });
  assert.deepEqual(right, left);
  assert.equal(scanCalls, 1);
  assert.equal(targetedPwdCalls, 1);
});

test("a late cwd request joins recovery after PID scan but before targeted pwd completes", async () => {
  let scanCalls = 0;
  let targetedPwdCalls = 0;
  let targetedStream;
  const connRef = { count: 1, shellCloseGeneration: 0 };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn: {
      exec(command, callback) {
        if (command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          scanCalls += 1;
          const stream = new EventEmitter();
          stream.stderr = new EventEmitter();
          stream.close = () => {};
          callback(null, stream);
          setImmediate(() => {
            stream.emit("data", Buffer.from("222\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
            stream.emit("close", 0);
          });
          return;
        }
        targetedPwdCalls += 1;
        targetedStream = new EventEmitter();
        targetedStream.stderr = new EventEmitter();
        targetedStream.close = () => {};
        callback(null, targetedStream);
      },
    },
  };
  const api = makeApi(session);

  const first = api.getSessionPwd(null, { sessionId: "session-1" });
  while (!targetedStream) await new Promise((resolve) => setImmediate(resolve));
  assert.equal(session.shellPid, undefined, "candidate PID stays private until pwd succeeds");
  const late = api.getSessionPwd(null, { sessionId: "session-1" });
  assert.equal(scanCalls, 1);
  assert.equal(targetedPwdCalls, 1);

  targetedStream.emit("data", Buffer.from("/new/cwd\n"));
  targetedStream.stderr.emit("data", Buffer.from("NETCATTY_LOGIN_PID=222\n"));
  targetedStream.emit("close", 0);
  const [left, right] = await Promise.all([first, late]);

  assert.deepEqual(left, { success: true, cwd: "/new/cwd" });
  assert.deepEqual(right, left);
  assert.equal(session.shellPid, "222");
  assert.equal(scanCalls, 1);
  assert.equal(targetedPwdCalls, 1);
});

test("targeted recovery ignores cwd returned after the session is replaced", async () => {
  let targetedStream;
  const connRef = { count: 1, shellCloseGeneration: 0 };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn: {
      exec(command, callback) {
        if (command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          const stream = new EventEmitter();
          stream.stderr = new EventEmitter();
          stream.close = () => {};
          callback(null, stream);
          setImmediate(() => {
            stream.emit("data", Buffer.from("222\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
            stream.emit("close", 0);
          });
          return;
        }
        targetedStream = new EventEmitter();
        targetedStream.stderr = new EventEmitter();
        targetedStream.close = () => {};
        callback(null, targetedStream);
      },
    },
  };
  const sessions = new Map([["session-1", session]]);
  const api = makeApi(session, [], { sessions });
  const pending = api.getSessionPwd(null, { sessionId: "session-1" });
  while (!targetedStream) await new Promise((resolve) => setImmediate(resolve));

  const replacement = { conn: session.conn, connRef, stream: {} };
  sessions.set("session-1", replacement);
  targetedStream.emit("data", Buffer.from("/old/cwd\n"));
  targetedStream.stderr.emit("data", Buffer.from("NETCATTY_LOGIN_PID=222\n"));
  targetedStream.emit("close", 0);
  const result = await pending;

  assert.equal(result.success, false);
  assert.equal(replacement.shellPid, undefined);
  assert.equal(session.shellPid, undefined);
});

test("a sibling close during targeted pwd invalidates the recovery result", async () => {
  let targetedStream;
  const connRef = {
    count: 1,
    shellCloseGeneration: 0,
    closedShellPids: new Set(),
    closedShellPidUnknown: false,
  };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn: {
      exec(command, callback) {
        if (command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) {
          const stream = new EventEmitter();
          stream.stderr = new EventEmitter();
          stream.close = () => {};
          callback(null, stream);
          setImmediate(() => {
            stream.emit("data", Buffer.from("222\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
            stream.emit("close", 0);
          });
          return;
        }
        targetedStream = new EventEmitter();
        targetedStream.stderr = new EventEmitter();
        targetedStream.close = () => {};
        callback(null, targetedStream);
      },
    },
  };
  const sessions = new Map([["session-1", session]]);
  const api = makeApi(session, [], { sessions });
  const pending = api.getSessionPwd(null, { sessionId: "session-1" });
  while (!targetedStream) await new Promise((resolve) => setImmediate(resolve));

  // A second shell opened and closed while targeted pwd was pending. Its local
  // session is gone again, but the close generation proves the terminal set
  // changed and the candidate can no longer be committed safely.
  connRef.shellCloseGeneration += 1;
  connRef.closedShellPids.add("222");
  targetedStream.emit("data", Buffer.from("/closed-sibling/cwd\n"));
  targetedStream.stderr.emit("data", Buffer.from("NETCATTY_LOGIN_PID=222\n"));
  targetedStream.emit("close", 0);
  const result = await pending;

  assert.equal(result.success, false);
  assert.equal(session.shellPid, undefined);
  assert.equal(session.blockUntargetedCwdProbe, true);
  assert.notEqual(session.parkedReconnectRisk, null);
});

test("targeted recovery open timeout preserves and disables the shared transport", async () => {
  const timers = [];
  const setTimeoutFn = (callback) => {
    const timer = { callback, active: true };
    timers.push(timer);
    return timer;
  };
  const clearTimeoutFn = (timer) => { if (timer) timer.active = false; };
  let execCalls = 0;
  let endCalls = 0;
  let destroyCalls = 0;
  const connRef = { count: 2, shellCloseGeneration: 0 };
  const conn = {
    end() { endCalls += 1; },
    destroy() { destroyCalls += 1; },
    exec(command, callback) {
      execCalls += 1;
      if (!command.includes("__NETCATTY_SHELL_SCAN_COMPLETE__")) return;
      const stream = new EventEmitter();
      stream.stderr = new EventEmitter();
      stream.close = () => {};
      callback(null, stream);
      stream.emit("data", Buffer.from("222\n__NETCATTY_SHELL_SCAN_COMPLETE__\n"));
      stream.emit("close", 0);
    },
  };
  const session = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["111"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn,
  };
  const sessions = new Map([["session-1", session]]);
  const api = makeApi(session, [], {
    sessions,
    setTimeout: setTimeoutFn,
    clearTimeout: clearTimeoutFn,
  });
  const pending = api.getSessionPwd(null, { sessionId: "session-1" });
  while (execCalls < 2) await Promise.resolve();

  sessions.delete("session-1");
  const openingTimer = timers.find((timer) => timer.active);
  assert.ok(openingTimer);
  openingTimer.callback();
  const result = await pending;

  assert.equal(result.success, false);
  assert.equal(connRef.cwdRecoveryDisabled, true);
  assert.equal(endCalls, 0);
  assert.equal(destroyCalls, 0);

  const replacement = {
    blockUntargetedCwdProbe: true,
    allowCwdRecovery: true,
    parkedReconnectRisk: { oldShellPids: ["222"], hasUnknownOldShell: false },
    connRef,
    stream: {},
    conn,
  };
  sessions.set("session-2", replacement);
  const replacementApi = createSessionOpsApi({
    sessions,
    setTimeout: setTimeoutFn,
    clearTimeout: clearTimeoutFn,
    quoteShellArg,
    log: () => {},
  });
  const retry = await replacementApi.getSessionPwd(null, { sessionId: "session-2" });
  assert.equal(retry.success, false);
  assert.equal(execCalls, 2, "disabled transport must not accumulate another hung open");
});

test("an SFTP reference does not make one terminal cwd ambiguous", async () => {
  const session = {
    connRef: { count: 2 },
    stream: {},
    conn: {
      exec(_command, callback) {
        callback(null, makePwdStream("/home/alice/project", "5151"));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: true, cwd: "/home/alice/project" });
  assert.equal(session.shellPid, "5151");
});

test("cwd probe keeps login-shell fallback when home fallback is disabled (#2886)", async () => {
  // After `sudo su`, the active shell cwd is often unreadable to the login-uid
  // exec channel. preferFreshBackend disables home guessing, but must still
  // fall back to the same-uid login shell cwd so terminal drag-drop SFTP
  // uploads land in a writable directory instead of failing closed.
  let command = "";
  const session = {
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(nextCommand, callback) {
        command = nextCommand;
        callback(null, makePwdStream("/home/alice", "4242"));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, {
    sessionId: "session-1",
    allowHomeFallback: false,
    allowLoginShellFallback: true,
  });

  assert.deepEqual(result, { success: true, cwd: "/home/alice" });
  assert.match(command, /ALLOW_HOME_FALLBACK=0/);
  assert.match(command, /ALLOW_LOGIN_FALLBACK=1/);
  assert.match(
    command,
    /if \[ -z "\$cwd" \] && \[ "\$pid" != "\$login" \] && \[ "\$ALLOW_LOGIN_FALLBACK" = "1" \]; then/,
  );
  assert.match(command, /\[ "\$ALLOW_HOME_FALLBACK" = "1" \] \|\| exit 1/);
});

test("cwd probe couples login-shell fallback to home fallback when unset", async () => {
  // captureInheritedCwd passes allowHomeFallback: false without opting into
  // login-shell fallback; the backend must keep ALLOW_LOGIN_FALLBACK=0 so a
  // failed active-shell probe fails closed and the caller can fall through to
  // lastCwd instead of inheriting the parent login shell directory after sudo.
  let command = "";
  const session = {
    shellPid: "4242",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(nextCommand, callback) {
        command = nextCommand;
        callback(null, makePwdStream("/home/alice", "4242"));
      },
    },
  };
  const api = makeApi(session);

  await api.getSessionPwd(null, {
    sessionId: "session-1",
    allowHomeFallback: false,
  });

  assert.match(command, /ALLOW_HOME_FALLBACK=0/);
  assert.match(command, /ALLOW_LOGIN_FALLBACK=0/);
  assert.equal(command.includes('print (bp != "" ? bp : start)'), false);
  assert.equal(command.includes('[ -n "$pid" ] || pid="$login"'), false);
});

async function captureCwdProbeScript(options) {
  let script = "";
  const api = makeApi({
    shellPid: options.shellPid || "7259",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(_command, callback) {
        callback(null, makePwdStream("/opt", options.shellPid || "7259"));
      },
    },
  }, [], {
    quoteShellArg(value) {
      if (value.startsWith("SELF=")) script = value;
      return quoteShellArg(value);
    },
  });
  await api.getSessionPwd(null, { sessionId: "session-1", ...options });
  assert.ok(script, "expected inner POSIX cwd probe script");
  return script;
}

test("cwd probe respects ALLOW_LOGIN_FALLBACK for nested shells when idle or running a foreground command (#4583, #2886)", async () => {
  const { spawnSync } = require("node:child_process");
  const idleTree = [
    "7258 1 Ss sshd-session",
    "7259 7258 Ss bash",
    "7263 7259 S+ sudo",
    "7265 7263 Ss sudo",
    "7266 7265 S+ bash",
  ].join("\n") + "\n";
  const sleepTree = [
    "7258 1 Ss sshd-session",
    "7259 7258 Ss bash",
    "7263 7259 S+ sudo",
    "7265 7263 Ss sudo",
    "7266 7265 S bash",
    "7380 7266 S+ sleep",
  ].join("\n") + "\n";

  const runProbe = (script, psOutput, readlinkMode = "both") => spawnSync("sh", ["-c", `
    ps() { printf '%s' "$TEST_PS_OUTPUT"; }
    readlink() {
      case "$1" in
        /proc/7259/cwd) printf '/root\\n'; return 0 ;;
        /proc/7266/cwd)
          if [ "$TEST_READLINK_MODE" = "both" ]; then
            printf '/opt\\n'; return 0
          fi
          return 1 ;;
        *) return 1 ;;
      esac
    }
    lsof() { return 1; }
    ${script}
  `], {
    encoding: "utf8",
    env: {
      ...process.env,
      TEST_PS_OUTPUT: psOutput,
      TEST_READLINK_MODE: readlinkMode,
    },
  });

  const strictScript = await captureCwdProbeScript({
    allowHomeFallback: false,
    allowLoginShellFallback: false,
  });
  assert.match(strictScript, /ALLOW_LOGIN_FALLBACK=0/);
  assert.equal(strictScript.includes('print (bp != "" ? bp : start)'), false);
  assert.equal(strictScript.includes('[ -n "$pid" ] || pid="$login"'), false);

  // Idle nested shell: picks deepest foreground shell 7266 (#1065).
  const strictIdle = runProbe(strictScript, idleTree, "both");
  assert.equal(strictIdle.status, 0, strictIdle.stderr);
  assert.equal(strictIdle.stdout, "/opt\n");

  // Running `sleep 10` in nested shell: no foreground shell exists; must fail
  // closed instead of returning outer login shell 7259's /root (#4583).
  const strictSleep = runProbe(strictScript, sleepTree, "both");
  assert.equal(strictSleep.status, 1, strictSleep.stderr);
  assert.equal(strictSleep.stdout, "");

  // Unreadable foreground sudo shell with fallback disabled: fails closed.
  const strictUnreadable = runProbe(strictScript, idleTree, "login-only");
  assert.equal(strictUnreadable.status, 1, strictUnreadable.stderr);
  assert.equal(strictUnreadable.stdout, "");

  const loginFallbackScript = await captureCwdProbeScript({
    allowHomeFallback: false,
    allowLoginShellFallback: true,
  });
  assert.match(loginFallbackScript, /ALLOW_LOGIN_FALLBACK=1/);

  // Unreadable foreground sudo shell with fallback enabled: returns login cwd (#2886).
  const fallbackUnreadable = runProbe(loginFallbackScript, idleTree, "login-only");
  assert.equal(fallbackUnreadable.status, 0, fallbackUnreadable.stderr);
  assert.equal(fallbackUnreadable.stdout, "/root\n");

  // Running command with login fallback enabled: falls back to login shell cwd.
  const fallbackSleep = runProbe(loginFallbackScript, sleepTree, "both");
  assert.equal(fallbackSleep.status, 0, fallbackSleep.stderr);
  assert.equal(fallbackSleep.stdout, "/root\n");
});

test("BusyBox ps failures use proc stat for Follow/Locate and login-shell fallback (#3588)", async (t) => {
  const { spawnSync } = require("node:child_process");
  const fixtureRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-busybox-cwd-"));
  t.after(() => fs.rmSync(fixtureRoot, { recursive: true, force: true }));
  const writeProcess = (pid, comm, ppid, pgrp, tty, tpgid, cwd) => {
    const dir = path.join(fixtureRoot, String(pid));
    fs.mkdirSync(path.join(dir, "fd"), { recursive: true });
    fs.writeFileSync(path.join(dir, "stat"), `${pid} (${comm}) S ${ppid} ${pgrp} 8100 ${tty} ${tpgid} 0 0 0\n`);
    fs.writeFileSync(path.join(dir, "comm"), `${comm}\n`);
    fs.writeFileSync(path.join(dir, "cmdline"), `/bin/${comm}\0`);
    fs.writeFileSync(path.join(dir, "environ"), "SSH_CONNECTION=client 1234 server 22\0");
    if (cwd) fs.symlinkSync(cwd, path.join(dir, "cwd"));
    fs.symlinkSync(tty ? "/dev/pts/0" : "/dev/null", path.join(dir, "fd/0"));
  };
  writeProcess(8050, "ash", 8000, 8050, 0, -1, "/wrong-probe");
  writeProcess(8100, "ash", 8000, 8100, 34816, 8300, "/root");
  // Non-shell ancestors must survive parsing even with spaces and nested parens.
  writeProcess(8200, "sudo (worker) (x)", 8100, 8300, 34816, 8300);
  writeProcess(8300, "ash", 8200, 8300, 34816, 8300, "/tmp");
  writeProcess(8400, "ash", 8300, 8400, 34816, 8300, "/wrong-background");
  writeProcess(9999, "sh", 8000, 9999, 0, -1);

  for (const allowLoginShellFallback of [false, true]) {
    const captured = await captureCwdProbeScript({ allowHomeFallback: false, allowLoginShellFallback });
    for (const discovery of ["known", "sibling", "connection"]) {
      // No siblings in connection mode: exercise the ps -p tty fallback too.
      const parent = discovery === "connection" ? 8001 : 8000;
      for (const pid of [8050, 8100]) {
        const file = path.join(fixtureRoot, String(pid), "stat");
        fs.writeFileSync(file, fs.readFileSync(file, "utf8").replace(/ S \d+ /, ` S ${parent} `));
      }
      const script = captured.replace("SELF=$$", "SELF=9999")
        .replace(/TARGET_LOGIN=\d+/, discovery === "known" ? "TARGET_LOGIN=8100" : "TARGET_LOGIN=")
        .replaceAll("/proc/", `${fixtureRoot}/`);
      const run = () => spawnSync("sh", ["-c", `
        NC_SSHD_PPID=8000
        ps() { printf '%s\\n' "ps: unrecognized option: $1" >&2; return 1; }
        readlink() {
          [ "$#" -eq 1 ] || { printf 'BusyBox readlink requires one argument\\n' >&2; return 1; }
          command readlink "$1"
        }
        lsof() { return 1; }
        ${script}
      `], { encoding: "utf8" });
      const label = `${discovery}, login fallback=${allowLoginShellFallback}`;
      const idle = run();
      assert.equal(idle.status, 0, `${label}: ${idle.stderr}`);
      assert.equal(idle.stdout, "/tmp\n", label);
      assert.match(idle.stderr, /NETCATTY_LOGIN_PID=8100/);

      // A foreground command takes the tty away from every shell. Strict
      // Follow and Locate must fail rather than silently returning /root.
      const activeStat = path.join(fixtureRoot, "8300/stat");
      const idleStat = fs.readFileSync(activeStat, "utf8");
      fs.writeFileSync(activeStat, idleStat.replace("34816 8300", "34816 8500"));
      const busy = run();
      assert.equal(busy.status, allowLoginShellFallback ? 0 : 1, `${label}: ${busy.stderr}`);
      assert.equal(busy.stdout, allowLoginShellFallback ? "/root\n" : "", label);
      // With no nested foreground shell, the login ash itself can be active.
      const loginStat = path.join(fixtureRoot, "8100/stat");
      const outerStat = fs.readFileSync(loginStat, "utf8");
      fs.writeFileSync(loginStat, outerStat.replace("34816 8300", "34816 8100"));
      const loginActive = run();
      assert.equal(loginActive.status, 0, `${label}: ${loginActive.stderr}`);
      assert.equal(loginActive.stdout, "/root\n", label);
      fs.writeFileSync(loginStat, outerStat);
      fs.writeFileSync(activeStat, idleStat);
    }
  }
});

test("getSessionPwd skips extra exec when singleChannelSsh is set", async () => {
  let execCalls = 0;
  const api = makeApi({
    singleChannelSsh: true, remoteSshVersion: "SSH-2.0-CLOUDBILITY-4.14",
    stream: {},
    conn: {
      exec() { execCalls += 1; },
    },
  });

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.match(result.error, /extra exec channels/);
  assert.equal(execCalls, 0);
});

test("listSessionDir skips extra exec when singleChannelSsh is set", async () => {
  let execCalls = 0;
  const api = makeApi({
    singleChannelSsh: true, remoteSshVersion: "SSH-2.0-CLOUDBILITY-4.14",
    stream: {},
    conn: {
      exec() { execCalls += 1; },
    },
  });

  const result = await api.listSessionDir(null, { sessionId: "session-1", path: "." });

  assert.equal(result.success, false);
  assert.match(result.error, /extra exec channels/);
  assert.deepEqual(result.entries, []);
  assert.equal(execCalls, 0);
});

test("getSessionPwd skips exec after the CloudLinker banner stamps the runtime capability", async () => {
  let execCalls = 0;
  const api = makeApi({
    ...optionsForPeerSingleChannel({}, { _remoteVer: "CloudLinker" }),
    remoteSshVersion: "CloudLinker",
    stream: {},
    conn: { exec() { execCalls += 1; } },
  });

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.equal(result.success, false);
  assert.match(result.error, /extra exec channels/);
  assert.equal(execCalls, 0);
});

for (const shellPid of [undefined, "4242"]) {
  test(`cwd probe fits Dropbear's limit with shell pid ${shellPid ?? "unknown"} (#3731)`, async (t) => {
    let command = "";
    const session = {
      shellPid,
      remoteSshVersion: "dropbear",
      connRef: { count: 1 },
      stream: {},
      conn: {
        exec(nextCommand, callback) {
          command = nextCommand;
          callback(null, makePwdStream("/owrt/root", "4242"));
        },
      },
    };
    const result = await makeApi(session).getSessionPwd(null, { sessionId: "session-1" });

    assert.deepEqual(result, { success: true, cwd: "/owrt/root" });
    const commandBytes = Buffer.byteLength(command, "utf8");
    t.diagnostic(`CWD command: ${commandBytes} bytes`);
    assert.ok(commandBytes <= 9000, `${commandBytes} exceeds Dropbear limit`);
    assert.ok(command.includes('readlink "/proc/$1/cwd"'));
    assert.ok(command.includes("-Fnt 2>/dev/null"));
    assert.ok(command.includes("_rc_test_cwd"), "preserve annotation validation");
    assert.ok(!command.includes("# Find the user's interactive shell"));
  });
}

test("OpenSSH peers keep the annotation-aware lsof cwd fallback (#3493)", async () => {
  let command = "";
  const session = {
    shellPid: "4242",
    remoteSshVersion: "OpenSSH_9.6",
    connRef: { count: 1 },
    stream: {},
    conn: {
      exec(nextCommand, callback) {
        command = nextCommand;
        callback(null, makePwdStream("/srv/app", "4242"));
      },
    },
  };
  const api = makeApi(session);

  const result = await api.getSessionPwd(null, { sessionId: "session-1" });

  assert.deepEqual(result, { success: true, cwd: "/srv/app" });
  assert.ok(command.includes("_rc_test_cwd"), "keep the #3493 annotation decode");
  assert.ok(command.includes("-Fnt 2>/dev/null"));
});
