"use strict";

const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");

const {
  SSH_CONFIG_MARKER_START,
  SSH_CONFIG_MARKER_END,
  buildSshBridgeConfigBlock,
  upsertSshBridgeConfigContent,
  removeSshBridgeConfigContent,
  installSshBridgeConfig,
  removeSshBridgeConfig,
  getSshBridgeConfigStatus,
  detectInstalledEditors,
  buildLaunchSpec,
  createExternalEditorBridge,
} = require("./externalEditorBridge.cjs");

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test("installSshBridgeConfig preserves existing user ~/.ssh/config and cleanly removes only Netcatty block", () => {
  const tmpDir = makeTempDir("nc-ext-editor-cfg-");
  const sshConfigPath = path.join(tmpDir, ".ssh", "config");
  const stateDir = path.join(tmpDir, "state");
  fs.mkdirSync(path.dirname(sshConfigPath), { recursive: true });

  const userConfig = [
    "Host github.com",
    "    User git",
    "    IdentityFile ~/.ssh/id_github",
    "",
  ].join("\n");
  fs.writeFileSync(sshConfigPath, userConfig, "utf8");

  try {
    const installed = installSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    assert.equal(installed.installed, true);
    assert.equal(installed.upToDate, true);

    const contentAfterInstall = fs.readFileSync(sshConfigPath, "utf8");
    assert.ok(contentAfterInstall.includes("Host github.com"));
    assert.ok(contentAfterInstall.includes(SSH_CONFIG_MARKER_START));
    assert.ok(contentAfterInstall.includes("Host *.netcatty"));
    assert.ok(contentAfterInstall.includes("StrictHostKeyChecking yes"));
    assert.ok(contentAfterInstall.includes(SSH_CONFIG_MARKER_END));

    // Re-installing updates in place without duplicating blocks.
    installSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    const contentAfterReinstall = fs.readFileSync(sshConfigPath, "utf8");
    assert.equal(contentAfterReinstall.split(SSH_CONFIG_MARKER_START).length, 2);

    // Removing restores user config cleanly.
    const removed = removeSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    assert.equal(removed.installed, false);
    const contentAfterRemove = fs.readFileSync(sshConfigPath, "utf8");
    assert.ok(contentAfterRemove.includes("Host github.com"));
    assert.ok(!contentAfterRemove.includes("Host *.netcatty"));
    assert.ok(!contentAfterRemove.includes(SSH_CONFIG_MARKER_START));
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("buildSshBridgeConfigBlock normalizes Windows paths with forward slashes for OpenSSH", () => {
  const block = buildSshBridgeConfigBlock({
    proxyLauncherPath: "C:\\Program Files\\Netcatty\\resources\\app.asar.unpacked\\electron\\cli\\netcatty-ssh-proxy.cmd",
    knownHostsPath: "C:\\Users\\Alice\\AppData\\Roaming\\Netcatty Dev\\dev\\ssh-bridge\\known_hosts",
    discoveryPath: "C:\\Users\\Alice\\AppData\\Roaming\\Netcatty Dev\\dev\\ssh-bridge\\discovery.json",
    platform: "win32",
  });
  assert.ok(
    block.includes(
      'ProxyCommand "C:/Program Files/Netcatty/resources/app.asar.unpacked/electron/cli/netcatty-ssh-proxy.cmd" %h "C:/Users/Alice/AppData/Roaming/Netcatty Dev/dev/ssh-bridge/discovery.json"',
    ),
  );
  assert.ok(block.includes('UserKnownHostsFile "C:/Users/Alice/AppData/Roaming/Netcatty Dev/dev/ssh-bridge/known_hosts"'));

  const upserted = upsertSshBridgeConfigContent("", block);
  assert.equal(removeSshBridgeConfigContent(upserted), "");
});

test("detectInstalledEditors finds Windows Zed and VS Code native .exe binaries cleanly", () => {
  const existing = new Set([
    path.join("C:\\Users\\dev\\AppData\\Local", "Programs", "Zed", "Zed.exe"),
    path.join("C:\\Users\\dev\\AppData\\Local", "Programs", "Microsoft VS Code", "Code.exe"),
  ]);
  const detected = detectInstalledEditors({
    platform: "win32",
    homedir: "C:\\Users\\dev",
    env: {
      LOCALAPPDATA: "C:\\Users\\dev\\AppData\\Local",
      ProgramFiles: "C:\\Program Files",
      PATH: "",
    },
    existsSync: (p) => existing.has(p),
  });
  assert.equal(detected.zed.available, true);
  assert.ok(detected.zed.detectedPath.endsWith("Zed.exe"));
  assert.equal(detected.vscode.available, true);
  assert.ok(detected.vscode.detectedPath.endsWith("Code.exe"));
  assert.equal(detected.cursor.available, false);
});

test("buildLaunchSpec uses structured argv and never injects shell strings", () => {
  const zedSpec = buildLaunchSpec({
    editorId: "zed",
    executablePath: "C:\\Users\\dev\\AppData\\Local\\Programs\\Zed\\Zed.exe",
    sshTarget: "prod-1234abcd.netcatty",
    remotePath: "/home/dev/a; rm -rf /; b",
    kind: "dir",
    platform: "win32",
  });
  assert.equal(zedSpec.command, "C:\\Users\\dev\\AppData\\Local\\Programs\\Zed\\Zed.exe");
  assert.deepEqual(zedSpec.args, ["ssh://prod-1234abcd.netcatty/home/dev/a%3B%20rm%20-rf%20/%3B%20b"]);

  // Custom placeholders expand in a single literal pass without interpreting `$&` or re-expanding `{kind}`.
  const customSpec = buildLaunchSpec({
    editorId: "custom",
    executablePath: "/usr/bin/custom-ed",
    customArgs: ["--target", "{sshTarget}", "{remotePath}", "{kind}"],
    sshTarget: "prod-1234abcd.netcatty",
    remotePath: "/tmp/report$&/{kind}",
    kind: "file",
    platform: "linux",
  });
  assert.deepEqual(customSpec.args, [
    "--target",
    "prod-1234abcd.netcatty",
    "/tmp/report$&/{kind}",
    "file",
  ]);

  assert.throws(() => buildLaunchSpec({
    editorId: "evil-shell",
    executablePath: "/bin/sh",
    sshTarget: "prod-1234abcd.netcatty",
    remotePath: "/tmp",
    platform: "linux",
  }));

  // Windows .cmd/.bat launchers must be rejected so remote filenames never enter cmd.exe.
  assert.throws(
    () => buildLaunchSpec({
      editorId: "custom",
      executablePath: "C:\\Tools\\editor.cmd",
      customArgs: ["{remotePath}"],
      sshTarget: "prod-1234abcd.netcatty",
      remotePath: "/tmp/report&calc.exe&report",
      kind: "file",
      platform: "win32",
    }),
    /\.cmd\/\.bat/i,
  );
  assert.throws(
    () => buildLaunchSpec({
      editorId: "vscode",
      executablePath: "C:\\Users\\dev\\AppData\\Local\\Programs\\Microsoft VS Code\\bin\\code.cmd",
      sshTarget: "prod-1234abcd.netcatty",
      remotePath: "/tmp/report.txt",
      kind: "file",
      platform: "win32",
    }),
    /\.cmd\/\.bat/i,
  );
});

test("openRemoteInExternalEditor registers bridge target and spawns with shell: false", async () => {
  const tmpDir = makeTempDir("nc-ext-editor-launch-");
  const spawns = [];
  const registered = [];

  const fakeSpawn = (cmd, args, opts) => {
    spawns.push({ cmd, args, opts });
    const child = new EventEmitter();
    child.unref = () => {};
    queueMicrotask(() => child.emit("spawn"));
    return child;
  };

  const bridge = createExternalEditorBridge({
    stateDir: path.join(tmpDir, "state"),
    platform: "linux",
    spawnImpl: fakeSpawn,
    sshChannelBridge: {
      async registerTarget(payload) {
        registered.push(payload);
        return { running: true, connected: true, bridgeHost: payload.bridgeHost };
      },
    },
  });

  // Override HOME for `~/.ssh/config` isolation during test.
  const origHome = process.env.HOME;
  process.env.HOME = tmpDir;
  try {
    const result = await bridge.openRemoteInExternalEditor({
      editorId: "zed",
      executablePath: "/usr/bin/zed",
      connectionMode: "bridge",
      bridgeHost: "web-deadbeef.netcatty",
      sessionId: "sess-42",
      hostId: "h-42",
      hostname: "10.0.0.9",
      port: 22,
      username: "deploy",
      remotePath: "/srv/app/main.ts",
      kind: "file",
    });

    assert.equal(result.ok, true);
    assert.equal(result.displayUri, "ssh://web-deadbeef.netcatty/srv/app/main.ts");
    assert.equal(registered.length, 1);
    assert.equal(registered[0].sessionId, "sess-42");
    assert.equal(spawns.length, 1);
    assert.equal(spawns[0].cmd, "/usr/bin/zed");
    assert.deepEqual(spawns[0].args, ["ssh://web-deadbeef.netcatty/srv/app/main.ts"]);
    assert.equal(spawns[0].opts.shell, false);

    // Trailing whitespace in POSIX filenames must be preserved verbatim and percent-encoded.
    const spacedResult = await bridge.openRemoteInExternalEditor({
      editorId: "zed",
      executablePath: "/usr/bin/zed",
      connectionMode: "bridge",
      bridgeHost: "web-deadbeef.netcatty",
      sessionId: "sess-42",
      hostId: "h-42",
      hostname: "10.0.0.9",
      port: 22,
      username: "deploy",
      remotePath: "/srv/app/report.txt ",
      kind: "file",
    });
    assert.equal(spacedResult.remotePath, "/srv/app/report.txt ");
    assert.equal(spacedResult.displayUri, "ssh://web-deadbeef.netcatty/srv/app/report.txt%20");
    assert.deepEqual(spawns[1].args, ["ssh://web-deadbeef.netcatty/srv/app/report.txt%20"]);

    // When registerTarget returns a backend-canonicalized bridgeHost (e.g. port override),
    // openRemoteInExternalEditor must launch the editor using that canonical alias.
    const canonicalBridge = createExternalEditorBridge({
      stateDir: path.join(tmpDir, "state"),
      platform: "linux",
      spawnImpl: fakeSpawn,
      sshChannelBridge: {
        async registerTarget() {
          return { running: true, connected: true, bridgeHost: "web-2222cafe.netcatty" };
        },
      },
    });
    const canonicalResult = await canonicalBridge.openRemoteInExternalEditor({
      editorId: "zed",
      executablePath: "/usr/bin/zed",
      connectionMode: "bridge",
      bridgeHost: "web-deadbeef.netcatty",
      sftpId: "sftp-1",
      hostId: "h-42",
      hostname: "10.0.0.9",
      port: 22,
      username: "deploy",
      remotePath: "/srv/app/main.ts",
      kind: "file",
    });
    assert.equal(canonicalResult.sshTarget, "web-2222cafe.netcatty");
    assert.equal(canonicalResult.displayUri, "ssh://web-2222cafe.netcatty/srv/app/main.ts");
    assert.deepEqual(spawns[2].args, ["ssh://web-2222cafe.netcatty/srv/app/main.ts"]);

    const cfgStatus = getSshBridgeConfigStatus({
      homedir: tmpDir,
      stateDir: path.join(tmpDir, "state"),
      platform: "linux",
    });
    assert.equal(cfgStatus.installed, true);
  } finally {
    process.env.HOME = origHome;
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("installSshBridgeConfig inserts before wildcard Host */Match rules and relocates legacy appended blocks", () => {
  const tmpDir = makeTempDir("nc-ext-editor-wildcard-");
  const sshConfigPath = path.join(tmpDir, ".ssh", "config");
  const stateDir = path.join(tmpDir, "state");
  fs.mkdirSync(path.dirname(sshConfigPath), { recursive: true });

  const userConfig = [
    "ServerAliveInterval 60",
    "",
    "Host github.com",
    "    User git",
    "",
    "Host *",
    "    ProxyCommand /usr/bin/custom-proxy %h %p",
    "    UserKnownHostsFile ~/.ssh/custom_known_hosts",
    "",
  ].join("\n");
  fs.writeFileSync(sshConfigPath, userConfig, "utf8");

  try {
    const installed = installSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    assert.equal(installed.installed, true);
    assert.equal(installed.upToDate, true);

    const content = fs.readFileSync(sshConfigPath, "utf8");
    const serverAliveIdx = content.indexOf("ServerAliveInterval 60");
    const githubIdx = content.indexOf("Host github.com");
    const bridgeIdx = content.indexOf("Host *.netcatty");
    const wildcardIdx = content.indexOf("Host *\n");
    assert.ok(serverAliveIdx >= 0 && serverAliveIdx < githubIdx, "top-level global option stays before Host blocks");
    assert.ok(bridgeIdx > githubIdx && bridgeIdx < wildcardIdx, "Host *.netcatty is placed before Host *");

    // Verify OpenSSH actually selects Netcatty's ProxyCommand and UserKnownHostsFile.
    let hasSsh = false;
    try {
      execFileSync("ssh", ["-V"], { stdio: "ignore" });
      hasSsh = true;
    } catch {
      hasSsh = false;
    }
    if (hasSsh) {
      const resolved = execFileSync("ssh", ["-G", "-F", sshConfigPath, "prod-01234567.netcatty"], {
        encoding: "utf8",
      });
      assert.match(resolved, /^proxycommand ".*netcatty-ssh-proxy" %h/im);
      assert.match(resolved, /^userknownhostsfile .*known_hosts/im);
      assert.doesNotMatch(resolved, /^proxycommand \/usr\/bin\/custom-proxy/im);
    }

    // Clean removal restores exact user config.
    removeSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    assert.equal(fs.readFileSync(sshConfigPath, "utf8"), userConfig);

    // Simulate a legacy installation appended AFTER `Host *`.
    const block = buildSshBridgeConfigBlock({
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      knownHostsPath: installed.knownHostsPath,
      discoveryPath: installed.discoveryPath,
      platform: "linux",
    });
    fs.writeFileSync(sshConfigPath, `${userConfig}\n${block}\n`, "utf8");

    const staleStatus = getSshBridgeConfigStatus({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    assert.equal(staleStatus.installed, true);
    assert.equal(staleStatus.upToDate, false);

    const updatedStatus = installSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "linux",
    });
    assert.equal(updatedStatus.installed, true);
    assert.equal(updatedStatus.upToDate, true);
    const relocated = fs.readFileSync(sshConfigPath, "utf8");
    assert.equal(relocated.split(SSH_CONFIG_MARKER_START).length, 2);
    assert.ok(relocated.indexOf("Host *.netcatty") < relocated.indexOf("Host *\n"));

    // Also handles `Host *` on line 1 and `Match all` blocks cleanly.
    const lineOneWildcard = "Host *\n    ProxyCommand /bin/false\n";
    const insertedTop = upsertSshBridgeConfigContent(lineOneWildcard, block);
    assert.ok(insertedTop.indexOf("Host *.netcatty") < insertedTop.indexOf("Host *\n"));
    assert.equal(removeSshBridgeConfigContent(insertedTop), lineOneWildcard);

    const matchAllConfig = "Match host *.corp.internal\n    User corp\n\nMatch all\n    UserKnownHostsFile /dev/null\n";
    const insertedBeforeMatch = upsertSshBridgeConfigContent(matchAllConfig, block);
    assert.ok(insertedBeforeMatch.indexOf("Match host *.corp.internal") < insertedBeforeMatch.indexOf("Host *.netcatty"));
    assert.ok(insertedBeforeMatch.indexOf("Host *.netcatty") < insertedBeforeMatch.indexOf("Match all"));
    assert.equal(removeSshBridgeConfigContent(insertedBeforeMatch), matchAllConfig);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("installSshBridgeConfig aborts and preserves existing ~/.ssh/config when reading fails", (t) => {
  if (process.platform === "win32" || (typeof process.getuid === "function" && process.getuid() === 0)) {
    t.skip("POSIX file-permission read failure test requires non-root POSIX environment");
    return;
  }

  const tmpDir = makeTempDir("nc-ext-editor-unreadable-");
  const sshConfigPath = path.join(tmpDir, ".ssh", "config");
  const stateDir = path.join(tmpDir, "state");
  fs.mkdirSync(path.dirname(sshConfigPath), { recursive: true, mode: 0o700 });

  const originalContent = "Host important.internal\n    User alice\n";
  fs.writeFileSync(sshConfigPath, originalContent, { encoding: "utf8", mode: 0o600 });
  fs.chmodSync(sshConfigPath, 0o000);

  try {
    assert.throws(
      () =>
        installSshBridgeConfig({
          sshConfigPath,
          stateDir,
          proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
          platform: "linux",
        }),
      (err) => err?.code === "EACCES",
    );

    fs.chmodSync(sshConfigPath, 0o600);
    assert.equal(fs.readFileSync(sshConfigPath, "utf8"), originalContent);
  } finally {
    try {
      fs.chmodSync(sshConfigPath, 0o600);
    } catch {
      // ignore
    }
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("installSshBridgeConfig and removeSshBridgeConfig preserve symlinked ~/.ssh/config", (t) => {
  if (process.platform === "win32") {
    t.skip("POSIX symlink test");
    return;
  }

  const tmpDir = makeTempDir("nc-ext-editor-symlink-");
  const dotfilesDir = path.join(tmpDir, "dotfiles");
  const realConfigPath = path.join(dotfilesDir, "ssh_config");
  const sshDir = path.join(tmpDir, ".ssh");
  const sshConfigPath = path.join(sshDir, "config");
  const stateDir = path.join(tmpDir, "state");

  fs.mkdirSync(dotfilesDir, { recursive: true });
  fs.mkdirSync(sshDir, { recursive: true, mode: 0o700 });
  const initialContent = "Host work\n    HostName 10.0.0.10\n";
  fs.writeFileSync(realConfigPath, initialContent, { encoding: "utf8", mode: 0o600 });
  fs.symlinkSync(realConfigPath, sshConfigPath);

  try {
    const installed = installSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "darwin",
    });
    assert.equal(installed.installed, true);
    assert.equal(fs.lstatSync(sshConfigPath).isSymbolicLink(), true, "symlink must not be replaced by a regular file");
    assert.equal(fs.realpathSync(sshConfigPath), fs.realpathSync(realConfigPath));
    assert.ok(fs.readFileSync(realConfigPath, "utf8").includes("Host *.netcatty"));

    const removed = removeSshBridgeConfig({
      sshConfigPath,
      stateDir,
      proxyLauncherPath: "/opt/netcatty/netcatty-ssh-proxy",
      platform: "darwin",
    });
    assert.equal(removed.installed, false);
    assert.equal(fs.lstatSync(sshConfigPath).isSymbolicLink(), true, "symlink must remain intact after removal");
    assert.equal(fs.readFileSync(realConfigPath, "utf8"), initialContent);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("buildSshBridgeConfigBlock escapes POSIX shell metacharacters and rejects newlines", () => {
  const block = buildSshBridgeConfigBlock({
    proxyLauncherPath: "/opt/my$dir/`app`/netcatty-ssh-proxy",
    knownHostsPath: "/tmp/kh",
    discoveryPath: "/tmp/$HOME/discovery.json",
    platform: "darwin",
  });
  assert.ok(
    block.includes('ProxyCommand "/opt/my\\$dir/\\`app\\`/netcatty-ssh-proxy" %h "/tmp/\\$HOME/discovery.json"'),
  );
  assert.throws(() => buildSshBridgeConfigBlock({
    proxyLauncherPath: "/opt/netcatty\nHost evil",
    knownHostsPath: "/tmp/kh",
    platform: "linux",
  }));
});

test("buildLaunchSpec resolves bundled CLI inside macOS .app bundles and avoids --args for single URLs", () => {
  const vscodeBundled = buildLaunchSpec({
    editorId: "vscode",
    executablePath: "/Applications/Visual Studio Code.app",
    sshTarget: "prod-1234abcd.netcatty",
    remotePath: "/srv/app",
    kind: "dir",
    platform: "darwin",
    existsSync: (p) => p === "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code",
  });
  assert.equal(vscodeBundled.command, "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code");
  assert.deepEqual(vscodeBundled.args, ["--folder-uri", "vscode-remote://ssh-remote+prod-1234abcd.netcatty/srv/app"]);

  const zedBundled = buildLaunchSpec({
    editorId: "zed",
    executablePath: "/Applications/Zed.app",
    sshTarget: "prod-1234abcd.netcatty",
    remotePath: "/srv/app",
    kind: "dir",
    platform: "darwin",
    existsSync: (p) => p === "/Applications/Zed.app/Contents/MacOS/cli",
  });
  assert.equal(zedBundled.command, "/Applications/Zed.app/Contents/MacOS/cli");
  assert.deepEqual(zedBundled.args, ["ssh://prod-1234abcd.netcatty/srv/app"]);

  // Without a bundled CLI, Zed's single ssh:// URI is passed directly to `open -a` (works for running apps).
  const zedFallback = buildLaunchSpec({
    editorId: "zed",
    executablePath: "/Applications/Zed.app",
    sshTarget: "prod-1234abcd.netcatty",
    remotePath: "/srv/app",
    kind: "dir",
    platform: "darwin",
    existsSync: () => false,
  });
  assert.equal(zedFallback.command, "open");
  assert.deepEqual(zedFallback.args, ["-a", "/Applications/Zed.app", "ssh://prod-1234abcd.netcatty/srv/app"]);
});
