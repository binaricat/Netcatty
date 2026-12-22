const test = require("node:test");
const assert = require("node:assert/strict");

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const {
  getSshDebugLogFilePath,
  setSshDebugLogFilePath,
  _appendSshDiagnosticLog,
  _createSshDiagnosticLogger,
  _getAvailableAgentSocket,
  _getSshDebugLogFilePath,
  _getSshDebugLogInfo,
  _setSshDebugLoggingEnabled,
  _shouldLogSshDebugMessage,
} = require("./sshBridge.cjs");
const tempDirBridge = require("./tempDirBridge.cjs");

test("SSH debug logging keeps handshake and key exchange messages", () => {
  assert.equal(
    _shouldLogSshDebugMessage("Handshake: KEX algorithm: diffie-hellman-group-exchange-sha1"),
    true,
  );
  assert.equal(
    _shouldLogSshDebugMessage("Handshake: (remote) KEX method: diffie-hellman-group14-sha1"),
    true,
  );
  assert.equal(
    _shouldLogSshDebugMessage("Outbound: Sending KEXDH_GEX_REQUEST"),
    true,
  );
  assert.equal(
    _shouldLogSshDebugMessage("Received DH GEX Group"),
    true,
  );
  assert.equal(
    _shouldLogSshDebugMessage("Outbound: Sending NEWKEYS"),
    true,
  );
});

test("SSH debug logging keeps auth messages but drops noisy channel data", () => {
  assert.equal(
    _shouldLogSshDebugMessage("Outbound: Sending USERAUTH_REQUEST (publickey -- check)"),
    true,
  );
  assert.equal(
    _shouldLogSshDebugMessage("Inbound: Received CHANNEL_DATA"),
    false,
  );
  assert.equal(
    _shouldLogSshDebugMessage("Outbound: Sending CHANNEL_WINDOW_ADJUST"),
    false,
  );
});

test("SSH diagnostic log defaults to Netcatty's managed temp directory", () => {
  const logPath = _getSshDebugLogFilePath();
  assert.equal(path.basename(path.dirname(logPath)), "Netcatty");
  assert.match(path.basename(logPath), /netcatty-ssh\.log$/);
});

test("SSH diagnostic logging can be enabled at runtime and writes safe connection events", () => {
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ssh-debug-"));
  const logPath = path.join(tempRoot, "ssh-debug.log");

  try {
    _setSshDebugLoggingEnabled(false, { logFilePath: logPath });
    _appendSshDiagnosticLog("connection closed", {
      hostname: "10.1.38.1",
      username: "alice",
      password: "secret",
      privateKey: "-----BEGIN PRIVATE KEY-----",
      reason: "closed",
    });
    assert.equal(fs.existsSync(logPath), false);

    _setSshDebugLoggingEnabled(true, { logFilePath: logPath });
    assert.equal(_getSshDebugLogFilePath(), logPath);

    _appendSshDiagnosticLog("connection closed", {
      hostname: "10.1.38.1",
      username: "alice",
      password: "secret",
      privateKey: "-----BEGIN PRIVATE KEY-----",
      reason: "closed",
    });

    const contents = fs.readFileSync(logPath, "utf8");
    assert.match(contents, /connection closed/);
    assert.match(contents, /10\.1\.38\.1/);
    assert.match(contents, /"reason":"closed"/);
    assert.doesNotMatch(contents, /secret/);
    assert.doesNotMatch(contents, /PRIVATE KEY/);
  } finally {
    _setSshDebugLoggingEnabled(false);
    fs.rmSync(tempRoot, { recursive: true, force: true });
  }
});

test("SSH diagnostic logger keeps each session's enabled state isolated", () => {
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ssh-debug-"));
  const logPath = path.join(tempRoot, "ssh-debug.log");

  try {
    _setSshDebugLoggingEnabled(false, { logFilePath: logPath });
    const enabledLogger = _createSshDiagnosticLogger(true);
    const disabledLogger = _createSshDiagnosticLogger(false);

    disabledLogger("disabled session closed", { hostname: "10.1.38.2" });
    enabledLogger("enabled session closed", { hostname: "10.1.38.1" });
    disabledLogger("disabled session error", { hostname: "10.1.38.3" });

    const contents = fs.readFileSync(logPath, "utf8");
    assert.match(contents, /enabled session closed/);
    assert.match(contents, /10\.1\.38\.1/);
    assert.doesNotMatch(contents, /disabled session/);
    assert.doesNotMatch(contents, /10\.1\.38\.2/);
    assert.doesNotMatch(contents, /10\.1\.38\.3/);
  } finally {
    _setSshDebugLoggingEnabled(false, { logFilePath: null });
    fs.rmSync(tempRoot, { recursive: true, force: true });
  }
});

test("SSH diagnostic log creates missing parent directories on ENOENT and reports accurate info", async () => {
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ssh-debug-mkdir-"));
  const nestedLogPath = path.join(tempRoot, "missing-parent", "nested", "netcatty-ssh.log");

  try {
    setSshDebugLogFilePath(nestedLogPath);
    assert.equal(fs.existsSync(path.dirname(nestedLogPath)), false);

    const before = await _getSshDebugLogInfo();
    assert.equal(before.path, nestedLogPath);
    assert.equal(before.exists, false);
    assert.equal(before.size, 0);

    const sessionLogger = _createSshDiagnosticLogger(true);
    sessionLogger("created nested directory", { hostname: "10.0.0.5" });

    assert.equal(fs.existsSync(nestedLogPath), true);
    const after = await _getSshDebugLogInfo();
    assert.equal(after.path, nestedLogPath);
    assert.equal(after.exists, true);
    assert.ok(after.size > 0);
    assert.match(fs.readFileSync(nestedLogPath, "utf8"), /created nested directory/);
  } finally {
    _setSshDebugLoggingEnabled(false, { logFilePath: null });
    fs.rmSync(tempRoot, { recursive: true, force: true });
  }
});

test("SSH debug log path refreshes when custom temp dir changes and honors shared canonical path", () => {
  const previousCustomTempDir = tempDirBridge.getCustomTempDir();
  const tempRoot = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ssh-debug-rebind-")));

  try {
    setSshDebugLogFilePath(null);
    const initialPath = getSshDebugLogFilePath();
    assert.match(path.basename(initialPath), /netcatty-ssh\.log$/);

    const customRoot = path.join(tempRoot, "custom-temp");
    const managedCustomDir = tempDirBridge.applyCustomTempDir(customRoot);
    const reboundPath = getSshDebugLogFilePath();
    assert.equal(path.dirname(reboundPath), managedCustomDir);
    assert.notEqual(reboundPath, initialPath);

    const sharedPath = path.join(tempRoot, "shared-from-main.log");
    setSshDebugLogFilePath(sharedPath);
    assert.equal(getSshDebugLogFilePath(), sharedPath);
  } finally {
    setSshDebugLogFilePath(null);
    tempDirBridge.applyCustomTempDir(previousCustomTempDir);
    fs.rmSync(tempRoot, { recursive: true, force: true });
  }
});

test("per-session diagnostic logger records Windows SSH agent check details even when global debug is off", async () => {
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ssh-win-agent-log-"));
  const logPath = path.join(tempRoot, "netcatty-ssh.log");

  try {
    _setSshDebugLoggingEnabled(false, { logFilePath: logPath });
    const sessionLogger = _createSshDiagnosticLogger(true);

    const socketPath = await _getAvailableAgentSocket(undefined, {
      platform: "win32",
      localEnv: { SSH_AUTH_SOCK: "//./pipe/1password-ssh-agent" },
      logger: sessionLogger,
      probeWindowsNamedPipe: async (pipePath) => {
        if (pipePath === "\\\\.\\pipe\\1password-ssh-agent") {
          return {
            pipePath,
            connectable: false,
            responsive: false,
            identityCount: null,
            error: "connect ENOENT \\\\.\\pipe\\1password-ssh-agent",
            errorCode: "ENOENT",
          };
        }
        return {
          pipePath,
          connectable: true,
          responsive: true,
          identityCount: 2,
          error: null,
          errorCode: null,
        };
      },
    });

    assert.equal(socketPath, "\\\\.\\pipe\\openssh-ssh-agent");
    const contents = fs.readFileSync(logPath, "utf8");
    assert.match(contents, /Windows SSH Agent check/);
    assert.match(contents, /"identityCount":2/);
    assert.match(contents, /"errorCode":"ENOENT"/);
    assert.match(contents, /1password-ssh-agent/);
    assert.match(contents, /openssh-ssh-agent/);
  } finally {
    _setSshDebugLoggingEnabled(false, { logFilePath: null });
    fs.rmSync(tempRoot, { recursive: true, force: true });
  }
});
