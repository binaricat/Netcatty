"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");

const {
  createOpenConnectionApi,
  DEFAULT_SFTP_SERVER_PATH,
  SFTP_PROBE_MARKER,
  STATIC_SFTP_SERVER_PATHS,
  shellQuote,
  extractProbedSftpServerPath,
  parseSshdConfigSftpServer,
  buildSudoSftpCommand,
  probeSftpServerPath,
} = require("./openConnection.cjs");

function wrapProbePath(serverPath) {
  return `${SFTP_PROBE_MARKER}${serverPath}${SFTP_PROBE_MARKER}\n`;
}

function makeExecStream() {
  const stream = new EventEmitter();
  stream.stderr = new EventEmitter();
  stream.written = [];
  stream.write = (data) => {
    stream.written.push(data);
  };
  stream.close = () => {};
  stream.end = () => {};
  stream.destroy = () => {};
  return stream;
}

function createMockProbeClient(handler) {
  const commands = [];
  return {
    commands,
    exec(command, execOptions, callback) {
      const done = typeof execOptions === "function" ? execOptions : callback;
      commands.push(command);
      const stream = makeExecStream();
      done(null, stream);
      setImmediate(() => {
        const response = handler(command, commands.length - 1, stream);
        if (!response) return;
        if (response.stdout) stream.emit("data", Buffer.from(response.stdout));
        if (response.stderr) stream.stderr.emit("data", Buffer.from(response.stderr));
        stream.emit("close", response.code ?? 0);
      });
    },
  };
}

test("STATIC_SFTP_SERVER_PATHS keeps FHS order and includes NixOS current-system path", () => {
  assert.deepEqual(STATIC_SFTP_SERVER_PATHS, [
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
    "/usr/libexec/sftp-server",
    "/usr/local/libexec/sftp-server",
    "/usr/local/lib/sftp-server",
    "/run/current-system/sw/libexec/sftp-server",
  ]);
});

test("probeSftpServerPath returns static FHS path in a single probe", async () => {
  const client = createMockProbeClient(() => ({
    code: 0,
    stdout: wrapProbePath("/usr/libexec/openssh/sftp-server"),
  }));

  const found = await probeSftpServerPath(client);
  assert.equal(found, "/usr/libexec/openssh/sftp-server");
  assert.equal(client.commands.length, 1);
  assert.match(client.commands[0], /\/usr\/lib\/openssh\/sftp-server/);
  assert.match(client.commands[0], /\/run\/current-system\/sw\/libexec\/sftp-server/);
  assert.ok(client.commands[0].includes(SFTP_PROBE_MARKER));
});

test("probeSftpServerPath returns NixOS /run/current-system/sw/libexec/sftp-server hit", async () => {
  const client = createMockProbeClient(() => ({
    code: 0,
    stdout: wrapProbePath("/run/current-system/sw/libexec/sftp-server"),
  }));

  const found = await probeSftpServerPath(client);
  assert.equal(found, "/run/current-system/sw/libexec/sftp-server");
  assert.equal(client.commands.length, 1);
});

test("probeSftpServerPath returns PATH hit via command -v sftp-server", async () => {
  const client = createMockProbeClient((command) => {
    assert.match(command, /command -v sftp-server/);
    return {
      code: 0,
      stdout: wrapProbePath("/nix/store/abcd1234-openssh-9.9p1/bin/sftp-server"),
    };
  });

  const found = await probeSftpServerPath(client);
  assert.equal(found, "/nix/store/abcd1234-openssh-9.9p1/bin/sftp-server");
  assert.equal(client.commands.length, 1);
});

test("extractProbedSftpServerPath isolates marked paths from surrounding noise and rejects unmarked or invalid paths", () => {
  assert.equal(
    extractProbedSftpServerPath(
      `Welcome to host!\n.bashrc init\n${wrapProbePath("/usr/libexec/openssh/sftp-server")}bye\n`,
    ),
    "/usr/libexec/openssh/sftp-server",
  );
  assert.equal(extractProbedSftpServerPath("/usr/libexec/openssh/sftp-server\n"), null);
  assert.equal(
    extractProbedSftpServerPath(`${SFTP_PROBE_MARKER}/usr/libexec/openssh/sftp-server\n`),
    null,
  );
  assert.equal(
    extractProbedSftpServerPath(`${SFTP_PROBE_MARKER}relative/sftp-server${SFTP_PROBE_MARKER}\n`),
    null,
  );
  assert.equal(
    extractProbedSftpServerPath(`${SFTP_PROBE_MARKER}/bad\npath${SFTP_PROBE_MARKER}\n`),
    null,
  );
});

test("probeSftpServerPath ignores noisy shell startup stdout before and after the marker", async () => {
  const nixPath = "/nix/store/noisy123-openssh-9.9p1/libexec/sftp-server";

  // 1. Noisy stdout on static/PATH probe
  const staticClient = createMockProbeClient(() => ({
    code: 0,
    stdout: [
      "Welcome to Ubuntu 24.04 LTS",
      "Last login: Mon Jan 1 00:00:00 2026",
      `${SFTP_PROBE_MARKER}/usr/libexec/openssh/sftp-server${SFTP_PROBE_MARKER}`,
      "shell cleanup message",
    ].join("\n"),
  }));
  assert.equal(
    await probeSftpServerPath(staticClient),
    "/usr/libexec/openssh/sftp-server",
  );

  // 2. Noisy stdout on sshd_config + verifyCmd probe
  const configClient = createMockProbeClient((command) => {
    if (command.includes("command -v sftp-server")) {
      return { code: 1, stdout: "MOTD banner from .bashrc\n" };
    }
    if (command.includes("/etc/ssh/sshd_config")) {
      return {
        code: 0,
        stdout: [
          "MOTD banner from .bashrc",
          `Subsystem sftp ${nixPath} -l INFO`,
          "trailing shell text",
        ].join("\n"),
      };
    }
    if (command.includes(`'${nixPath}'`)) {
      assert.ok(command.includes(SFTP_PROBE_MARKER));
      return {
        code: 0,
        stdout: `banner before\n${wrapProbePath(nixPath)}banner after\n`,
      };
    }
    throw new Error(`Unexpected command: ${command}`);
  });
  assert.equal(await probeSftpServerPath(configClient), nixPath);

  // 3. Noisy stdout on sshd sibling probe
  const siblingClient = createMockProbeClient((command) => {
    if (command.includes("command -v sftp-server")) {
      return { code: 1, stdout: "banner before\n" };
    }
    if (command.includes("/etc/ssh/sshd_config")) {
      return { code: 0, stdout: "banner before\nSubsystem sftp internal-sftp\n" };
    }
    if (command.includes("readlink -f")) {
      assert.ok(command.includes(SFTP_PROBE_MARKER));
      return {
        code: 0,
        stdout: `MOTD prefix ${wrapProbePath(nixPath)}MOTD suffix\n`,
      };
    }
    throw new Error(`Unexpected command: ${command}`);
  });
  assert.equal(await probeSftpServerPath(siblingClient), nixPath);
});

test("parseSshdConfigSftpServer parses NixOS paths, flags, tabs, quotes, comments, and skips internal-sftp", () => {
  assert.equal(
    parseSshdConfigSftpServer([
      "# Subsystem sftp /fake/commented/sftp-server",
      "Port 22",
      "Subsystem sftp /nix/store/0123abcd-openssh-9.9p1/libexec/sftp-server -f AUTH -l INFO",
    ].join("\n")),
    "/nix/store/0123abcd-openssh-9.9p1/libexec/sftp-server",
  );

  assert.equal(
    parseSshdConfigSftpServer(
      '  SUBSYSTEM\tSFTP\t"/opt/open ssh/libexec/sftp-server" -l VERBOSE\n',
    ),
    "/opt/open ssh/libexec/sftp-server",
  );

  assert.equal(
    parseSshdConfigSftpServer(
      "subsystem=sftp '/nix/store/xyz-openssh/libexec/sftp-server' -f DAEMON",
    ),
    "/nix/store/xyz-openssh/libexec/sftp-server",
  );

  assert.equal(
    parseSshdConfigSftpServer([
      "Subsystem sftp internal-sftp",
      "Subsystem sftp internal-sftp-session -l INFO",
    ].join("\n")),
    null,
  );

  assert.equal(
    parseSshdConfigSftpServer([
      "Subsystem sftp internal-sftp",
      "Subsystem sftp /nix/store/fallback-openssh/libexec/sftp-server",
    ].join("\n")),
    "/nix/store/fallback-openssh/libexec/sftp-server",
  );

  assert.equal(parseSshdConfigSftpServer("Subsystem sftp relative/sftp-server"), null);
  assert.equal(parseSshdConfigSftpServer(""), null);
});

test("probeSftpServerPath discovers NixOS path from sshd_config and verifies test -x", async () => {
  const nixPath = "/nix/store/99887766-openssh-9.9p1/libexec/sftp-server";
  const client = createMockProbeClient((command) => {
    if (command.includes("command -v sftp-server")) {
      return { code: 1, stdout: "" };
    }
    if (command.includes("/etc/ssh/sshd_config")) {
      return {
        code: 0,
        stdout: `# override default\nSubsystem sftp ${nixPath} -f AUTH -l INFO\n`,
      };
    }
    if (command.includes(`'${nixPath}'`)) {
      return { code: 0, stdout: wrapProbePath(nixPath) };
    }
    throw new Error(`Unexpected command: ${command}`);
  });

  const found = await probeSftpServerPath(client);
  assert.equal(found, nixPath);
  assert.equal(client.commands.length, 3);
  assert.match(client.commands[2], /test -x/);
});

test("probeSftpServerPath falls back to sshd sibling when static, PATH, and sshd_config miss", async () => {
  const siblingPath = "/nix/store/deadbeef-openssh-9.9p1/libexec/sftp-server";
  const client = createMockProbeClient((command) => {
    if (command.includes("command -v sftp-server")) {
      return { code: 1, stdout: "" };
    }
    if (command.includes("/etc/ssh/sshd_config")) {
      return { code: 0, stdout: "Subsystem sftp internal-sftp\n" };
    }
    if (command.includes("readlink -f")) {
      assert.match(command, /\/run\/current-system\/sw\/bin\/sshd/);
      assert.match(command, /\/usr\/sbin\/sshd/);
      assert.match(command, /libexec\/sftp-server/);
      assert.match(command, /libexec\/openssh\/sftp-server/);
      assert.match(command, /lib\/openssh\/sftp-server/);
      assert.match(command, /lib\/ssh\/sftp-server/);
      return { code: 0, stdout: wrapProbePath(siblingPath) };
    }
    throw new Error(`Unexpected command: ${command}`);
  });

  const found = await probeSftpServerPath(client);
  assert.equal(found, siblingPath);
  assert.equal(client.commands.length, 3);
});

test("probeSftpServerPath rejects malformed probe output and falls back to default path", async () => {
  const client = createMockProbeClient((command) => {
    if (command.includes("command -v sftp-server")) {
      return { code: 0, stdout: "line1\n/usr/lib/openssh/sftp-server\n" };
    }
    if (command.includes("/etc/ssh/sshd_config")) {
      return { code: 0, stdout: "" };
    }
    return { code: 0, stdout: wrapProbePath("relative/sftp-server") };
  });

  const found = await probeSftpServerPath(client);
  assert.equal(found, DEFAULT_SFTP_SERVER_PATH);
  assert.equal(found, "/usr/lib/openssh/sftp-server");
});

test("probeSftpServerPath falls back to /usr/lib/openssh/sftp-server when nothing is found", async () => {
  const client = createMockProbeClient(() => ({ code: 1, stdout: "" }));

  const found = await probeSftpServerPath(client);
  assert.equal(found, "/usr/lib/openssh/sftp-server");
  assert.equal(client.commands.length, 3);
});

test("buildSudoSftpCommand safely quotes serverPath as $1", () => {
  assert.equal(
    buildSudoSftpCommand("/nix/store/abc-openssh/libexec/sftp-server"),
    `sudo -S -p 'SUDOPASSWORD:' sh -c 'printf SFTPREADY; exec "$1" -e' _ '/nix/store/abc-openssh/libexec/sftp-server'`,
  );

  assert.equal(
    buildSudoSftpCommand("/opt/my ssh/sftp-server"),
    `sudo -S -p 'SUDOPASSWORD:' sh -c 'printf SFTPREADY; exec "$1" -e' _ '/opt/my ssh/sftp-server'`,
  );

  assert.equal(
    buildSudoSftpCommand("/opt/o'reilly/sftp-server"),
    `sudo -S -p 'SUDOPASSWORD:' sh -c 'printf SFTPREADY; exec "$1" -e' _ '/opt/o'\\''reilly/sftp-server'`,
  );

  const hostile = "/opt/$(id);`whoami`;$HOME/sftp-server";
  assert.equal(
    buildSudoSftpCommand(hostile),
    `sudo -S -p 'SUDOPASSWORD:' sh -c 'printf SFTPREADY; exec "$1" -e' _ ${shellQuote(hostile)}`,
  );
});

test("connectSudoSftp discovers NixOS sftp-server and passes it safely to sudo sh -c", async () => {
  const nixPath = "/nix/store/11223344-openssh-9.9p1/libexec/sftp-server";
  const execCommands = [];
  let sudoStream = null;
  let wrapperInitCalled = false;

  class MockSFTPWrapper extends EventEmitter {
    constructor(client, chanInfo) {
      super();
      this.client = client;
      this.chanInfo = chanInfo;
    }

    _init() {
      wrapperInitCalled = true;
      queueMicrotask(() => this.emit("ready"));
    }

    push() {}
  }

  const { connectSudoSftp } = createOpenConnectionApi({
    SFTPWrapper: MockSFTPWrapper,
  });

  const client = {
    _chanMgr: {
      updated: null,
      update(id, sftp) {
        this.updated = { id, sftp };
      },
    },
    exec(command, execOptions, callback) {
      const done = typeof execOptions === "function" ? execOptions : callback;
      execCommands.push(command);
      const stream = makeExecStream();
      stream.incoming = { id: 7 };
      stream.outgoing = { id: 7 };
      done(null, stream);

      if (command.startsWith("sudo -S")) {
        sudoStream = stream;
        setImmediate(() => {
          stream.stderr.emit("data", Buffer.from("SUDOPASSWORD:"));
          setImmediate(() => {
            stream.emit("data", Buffer.from("SFTPREADY"));
          });
        });
        return;
      }

      setImmediate(() => {
        if (command.includes("command -v sftp-server")) {
          stream.emit("close", 1);
        } else if (command.includes("/etc/ssh/sshd_config")) {
          stream.emit("data", Buffer.from(`Subsystem sftp ${nixPath} -l INFO\n`));
          stream.emit("close", 0);
        } else if (command.includes(`'${nixPath}'`)) {
          stream.emit("data", Buffer.from(wrapProbePath(nixPath)));
          stream.emit("close", 0);
        } else {
          stream.emit("close", 1);
        }
      });
    },
  };

  // connectSudoSftp unrefs its 1000ms stabilization timer, so keep the test
  // event loop alive until the mocked handshake settles (a real SSH socket does this).
  const keepAlive = setInterval(() => {}, 100);
  let sftp;
  try {
    sftp = await connectSudoSftp(client, "super-secret");
  } finally {
    clearInterval(keepAlive);
  }
  assert.ok(sftp instanceof MockSFTPWrapper);
  assert.equal(wrapperInitCalled, true);
  assert.deepEqual(sudoStream.written, ["super-secret\n"]);
  assert.equal(client._chanMgr.updated?.id, 7);
  assert.equal(client._chanMgr.updated?.sftp, sftp);
  assert.equal(
    execCommands[execCommands.length - 1],
    `sudo -S -p 'SUDOPASSWORD:' sh -c 'printf SFTPREADY; exec "$1" -e' _ '${nixPath}'`,
  );
});
