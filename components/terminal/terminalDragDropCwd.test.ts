import test from "node:test";
import assert from "node:assert/strict";

import type { Terminal } from "@xterm/xterm";
import type { DropEntry } from "../../lib/sftpFileUtils";
import type { Host } from "../../types";
import { TerminalDropNeedsSudoError } from "../../domain/sftpDropElevation";
import {
  ActiveTerminalCwdUnavailableError,
  DEFAULT_RZ_MISSING_FALLBACK_TIMEOUT_MS,
  handleRemoteTerminalDropEntries,
  handleTerminalFileDrop,
  resolveTerminalDropErrorMessage,
} from "./hooks/useTerminalDragDrop";
import { resolvePasswordAuthSftpHost } from "../../domain/authIdentityPicker";

const host = {
  id: "host-1",
  label: "Host",
  hostname: "example.com",
  port: 22,
  username: "alice",
  protocol: "ssh",
} as Host;

const dropEntries: DropEntry[] = [
  {
    file: null,
    relativePath: "report.txt",
    isDirectory: false,
  },
];

test("terminal drag-drop allows the full ZMODEM startup window before falling back", () => {
  assert.equal(DEFAULT_RZ_MISSING_FALLBACK_TIMEOUT_MS, 15_000);
});

test("terminal drag-drop shows actionable guidance when the active directory is unknown", () => {
  const requestedKeys: string[] = [];
  const message = resolveTerminalDropErrorMessage(
    new ActiveTerminalCwdUnavailableError(),
    (key) => {
      requestedKeys.push(key);
      return `translated:${key}`;
    },
  );

  assert.equal(message, "translated:terminal.dragDrop.destinationUnknown");
  assert.deepEqual(requestedKeys, ["terminal.dragDrop.destinationUnknown"]);
});

test("terminal drag-drop asks to enable sudo when /root is not writable as the login user", () => {
  const requestedKeys: string[] = [];
  const message = resolveTerminalDropErrorMessage(
    new TerminalDropNeedsSudoError(),
    (key) => {
      requestedKeys.push(key);
      return `translated:${key}`;
    },
  );

  assert.equal(message, "translated:terminal.dragDrop.needsSudoElevation");
  assert.deepEqual(requestedKeys, ["terminal.dragDrop.needsSudoElevation"]);
});

test("local folder drop writes only the selected path without accessing the directory tree", async () => {
  const path = "/Users/alice/projects/large-folder";
  const transfer = {
    files: [{ path }],
    get items() { throw new Error("local path insertion must not enumerate upload entries"); },
  } as unknown as DataTransfer;
  const writes: string[] = [];
  await handleTerminalFileDrop(transfer, {
    host: { ...host, protocol: "local" },
    isLocalConnection: true,
    shellType: "posix",
    resolveSftpInitialPath: async () => { throw new Error("unexpected SFTP lookup"); },
    scrollToBottomAfterProgrammaticInput: () => {},
    sessionId: "local",
    sessionRef: { current: "local" },
    terminalBackend: { writeToSession: (_id, data) => { writes.push(data); } },
    termRef: { current: { focus() {} } as Terminal },
  });

  assert.deepEqual(writes, [path]);
});

for (const isLocalConnection of [true, false]) {
  test(`a refused or outdated plugin drop sends nothing to a ${isLocalConnection ? "local" : "remote"} terminal`, async () => {
    const sent: unknown[] = [];
    const transfer = {
      files: [{ path: "/tmp/secret.txt", name: "secret.txt" }],
      items: [],
    } as unknown as DataTransfer;
    const options: Parameters<typeof handleTerminalFileDrop>[1] = {
      host: isLocalConnection ? { ...host, protocol: "local" } : host,
      isLocalConnection,
      shellType: "posix",
      resolveSftpInitialPath: async () => "/tmp",
      onOpenSftp: () => { sent.push("sftp"); },
      scrollToBottomAfterProgrammaticInput: () => {},
      sessionId: "s",
      sessionRef: { current: "s" },
      terminalBackend: {
        writeToSession: (_id, data) => { sent.push(data); },
        startZmodemDragDropUpload: async (...args) => { sent.push(args); return { success: true }; },
      },
      termRef: { current: { focus() {} } as Terminal },
    };
    const available = { authorize: async () => {}, assertAvailable: () => {} };
    await assert.rejects(handleTerminalFileDrop(transfer, options, {
      ...available, authorize: async () => { throw new Error("denied"); },
    }), /denied/);
    let authorized = false;
    await assert.rejects(handleTerminalFileDrop(transfer, options, {
      authorize: async () => { authorized = true; },
      assertAvailable: () => { assert.equal(authorized, true); throw new Error("closed"); },
    }), /closed/);
    assert.deepEqual(sent, []);
  });
}

test("remote SSH terminal drop triggers ZMODEM drag-drop upload", async () => {
  let uploadedFiles: unknown;
  let uploadedSessionId: string | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [
      {
        file: {
          name: "report.txt",
          arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
        } as File,
        relativePath: "report.txt",
        isDirectory: false,
      },
    ],
    host,
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      startZmodemDragDropUpload: async (sessionId, files) => {
        uploadedSessionId = sessionId;
        uploadedFiles = files;
        return { success: true };
      },
    },
  });

  assert.equal(uploadedSessionId, "session-1");
  assert.equal(Array.isArray(uploadedFiles), true);
  const files = uploadedFiles as Array<{ name: string; remoteName: string; data?: ArrayBuffer }>;
  assert.equal(files.length, 1);
  assert.equal(files[0].name, "report.txt");
  assert.equal(files[0].remoteName, "report.txt");
  assert.ok(files[0].data);
});

test("remote SSH terminal drop stays on ZMODEM when rz starts", async () => {
  let openedSftp = false;
  let zmodemCallback: ((event: { type: string; transferType?: string }) => void) | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [
      {
        file: {
          name: "report.txt",
          arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
        } as File,
        relativePath: "report.txt",
        isDirectory: false,
      },
    ],
    host,
    onOpenSftp: () => {
      openedSftp = true;
    },
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      cancelZmodem: () => {},
      onSessionData: () => () => {},
      onZmodemEvent: (_sessionId, cb) => {
        zmodemCallback = cb;
        return () => {
          zmodemCallback = undefined;
        };
      },
      startZmodemDragDropUpload: async (_sessionId, _files, uploadCommand) => {
        assert.match(uploadCommand ?? "", /NetcattyRzMissing=/);
        zmodemCallback?.({ type: "detect", transferType: "upload" });
        return { success: true };
      },
    },
  });

  assert.equal(openedSftp, false);
});

test("remote SSH terminal drop still waits for rz after the old 2.5 second deadline", async () => {
  let openedSftp = false;
  let zmodemCallback: ((event: { type: string; transferType?: string }) => void) | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{
      file: {
        name: "report.txt",
        arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
      } as File,
      relativePath: "report.txt",
      isDirectory: false,
    }],
    host,
    onOpenSftp: () => { openedSftp = true; },
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      cancelZmodem: () => {},
      onSessionData: () => () => {},
      onZmodemEvent: (_sessionId, cb) => {
        zmodemCallback = cb;
        return () => { zmodemCallback = undefined; };
      },
      startZmodemDragDropUpload: async () => {
        setTimeout(() => {
          zmodemCallback?.({ type: "detect", transferType: "upload" });
        }, 2_600);
        return { success: true };
      },
    },
  });

  assert.equal(openedSftp, false);
});

test("serial terminal drop does not wrap rz with an SSH shell fallback", async () => {
  let uploadCommandSeen: string | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [
      {
        file: {
          name: "report.txt",
          arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
        } as File,
        relativePath: "report.txt",
        isDirectory: false,
      },
    ],
    host: { ...host, protocol: "serial" } as Host,
    onOpenSftp: () => {},
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      cancelZmodem: () => {},
      onSessionData: () => () => {},
      startZmodemDragDropUpload: async (_sessionId, _files, uploadCommand) => {
        uploadCommandSeen = uploadCommand;
        return { success: true };
      },
    },
  });

  assert.equal(uploadCommandSeen, undefined);
});

test("telnet terminal drop does not wrap rz with an SSH shell fallback", async () => {
  let uploadCommandSeen: string | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [
      {
        file: {
          name: "report.txt",
          arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
        } as File,
        relativePath: "report.txt",
        isDirectory: false,
      },
    ],
    host: { ...host, protocol: "telnet" } as Host,
    onOpenSftp: () => {},
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      cancelZmodem: () => {},
      onSessionData: () => () => {},
      startZmodemDragDropUpload: async (_sessionId, _files, uploadCommand) => {
        uploadCommandSeen = uploadCommand;
        return { success: true };
      },
    },
  });

  assert.equal(uploadCommandSeen, undefined);
});

test("network device drop falls back to SFTP upload with a freshly resolved cwd", async () => {
  let receivedOptions: { preferFreshBackend?: boolean } | undefined;
  let openedPath: string | undefined;
  let openedEntries: DropEntry[] | undefined;
  let openedSessionId: string | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries,
    host,
    isNetworkDevice: true,
    onOpenSftp: (_host, initialPath, pendingUploadEntries, sourceSessionId) => {
      openedPath = initialPath;
      openedEntries = pendingUploadEntries;
      openedSessionId = sourceSessionId;
    },
    resolveSftpInitialPath: async (options) => {
      receivedOptions = options;
      return "/srv/app/current";
    },
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
    },
  });

  assert.deepEqual(receivedOptions, {
    preferFreshBackend: true,
    requireActiveShellCwd: true,
  });
  assert.equal(openedPath, "/srv/app/current");
  assert.equal(openedEntries, dropEntries);
  assert.equal(openedSessionId, "session-1");
});

test("remote SSH terminal drop falls back to SFTP when rz is unavailable", async () => {
  let receivedOptions: { preferFreshBackend?: boolean } | undefined;
  let openedPath: string | undefined;
  let openedEntries: DropEntry[] | undefined;
  let openedSessionId: string | undefined;
  let dataCallback: ((chunk: string) => void) | undefined;
  let cancelled: { sessionId: string; interrupt?: boolean } | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [
      {
        file: {
          name: "report.txt",
          arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
        } as File,
        relativePath: "report.txt",
        isDirectory: false,
      },
    ],
    host,
    onOpenSftp: (_host, initialPath, pendingUploadEntries, sourceSessionId) => {
      openedPath = initialPath;
      openedEntries = pendingUploadEntries;
      openedSessionId = sourceSessionId;
    },
    resolveSftpInitialPath: async (options) => {
      receivedOptions = options;
      return "/srv/app/current";
    },
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      onSessionData: (_sessionId: string, cb: (chunk: string) => void) => {
        dataCallback = cb;
        return () => {
          dataCallback = undefined;
        };
      },
      cancelZmodem: (sessionId: string, options?: { interrupt?: boolean }) => {
        cancelled = { sessionId, interrupt: options?.interrupt };
      },
      startZmodemDragDropUpload: async (_sessionId, _files, uploadCommand) => {
        assert.match(uploadCommand ?? "", /NetcattyRzMissing=/);
        assert.equal((uploadCommand ?? "").includes("\u001b]1337;NetcattyRzMissing="), false);
        const token = uploadCommand?.match(/NetcattyRzMissing=([A-Za-z0-9_-]+)/)?.[1];
        assert.ok(token);
        dataCallback?.(`\u001b]1337;NetcattyRzMissing=${token}\u0007`);
        return { success: true };
      },
    },
  });

  assert.deepEqual(receivedOptions, {
    preferFreshBackend: true,
    requireActiveShellCwd: true,
  });
  assert.equal(openedPath, "/srv/app/current");
  assert.equal(openedEntries?.length, 1);
  assert.equal(openedEntries?.[0].relativePath, "report.txt");
  assert.equal(openedSessionId, "session-1");
  assert.deepEqual(cancelled, { sessionId: "session-1", interrupt: false });
});

test("remote SSH terminal drop falls back to SFTP when rz never starts", async () => {
  let receivedOptions: { preferFreshBackend?: boolean } | undefined;
  let openedPath: string | undefined;
  let openedEntries: DropEntry[] | undefined;
  let cancelled: { sessionId: string; interrupt?: boolean } | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [
      {
        file: {
          name: "report.txt",
          arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
        } as File,
        relativePath: "report.txt",
        isDirectory: false,
      },
    ],
    host,
    onOpenSftp: (_host, initialPath, pendingUploadEntries) => {
      openedPath = initialPath;
      openedEntries = pendingUploadEntries;
    },
    resolveSftpInitialPath: async (options) => {
      receivedOptions = options;
      return "/srv/app/current";
    },
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      onSessionData: () => () => {},
      cancelZmodem: (sessionId: string, options?: { interrupt?: boolean }) => {
        cancelled = { sessionId, interrupt: options?.interrupt };
      },
      startZmodemDragDropUpload: async () => ({ success: true }),
    },
    rzMissingFallbackTimeoutMs: 1,
  });

  assert.deepEqual(receivedOptions, {
    preferFreshBackend: true,
    requireActiveShellCwd: true,
  });
  assert.equal(openedPath, "/srv/app/current");
  assert.equal(openedEntries?.length, 1);
  assert.deepEqual(cancelled, { sessionId: "session-1", interrupt: true });
});

test("remote SSH folder drop uses SFTP to preserve directory structure", async () => {
  let openedEntries: DropEntry[] | undefined;
  let originSessionId: string | undefined;
  let sourceSessionId: string | undefined;
  let zmodemStarted = false;

  const folderEntries: DropEntry[] = [
    {
      file: null,
      relativePath: "docs",
      isDirectory: true,
    },
    {
      file: {
        name: "guide.txt",
        arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer,
      } as File,
      relativePath: "docs/guide.txt",
      isDirectory: false,
    },
  ];

  await handleRemoteTerminalDropEntries({
    dropEntries: folderEntries,
    host,
    onOpenSftp: (_host, _initialPath, pendingUploadEntries, origin, source) => {
      openedEntries = pendingUploadEntries;
      originSessionId = origin;
      sourceSessionId = source;
    },
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "session-1",
    terminalBackend: {
      writeToSession: () => {},
      startZmodemDragDropUpload: async () => {
        zmodemStarted = true;
        return { success: true };
      },
    },
  });

  assert.equal(zmodemStarted, false);
  assert.equal(openedEntries, folderEntries);
  assert.equal(originSessionId, "session-1");
  assert.equal(sourceSessionId, "session-1");
});

test("Mosh folder drop keeps its origin but opens a fresh SFTP route", async () => {
  let originSessionId: string | undefined;
  let sourceSessionId: string | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
    host: { ...host, moshEnabled: true },
    onOpenSftp: (_host, _path, _entries, origin, source) => {
      originSessionId = origin;
      sourceSessionId = source;
    },
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "mosh-session",
    terminalBackend: { writeToSession: () => {} },
  });

  assert.equal(originSessionId, "mosh-session");
  assert.equal(sourceSessionId, undefined);
});

test("ET rz fallback keeps its origin but opens a fresh SFTP route", async () => {
  let originSessionId: string | undefined;
  let sourceSessionId: string | undefined;
  let dataCallback: ((chunk: string) => void) | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{
      file: {
        name: "report.txt",
        arrayBuffer: async () => new Uint8Array([1]).buffer,
      } as File,
      relativePath: "report.txt",
      isDirectory: false,
    }],
    host: { ...host, etEnabled: true },
    onOpenSftp: (_host, _path, _entries, origin, source) => {
      originSessionId = origin;
      sourceSessionId = source;
    },
    resolveSftpInitialPath: async () => "/srv/app/current",
    sessionId: "et-session",
    terminalBackend: {
      writeToSession: () => {},
      onSessionData: (_sessionId, callback) => {
        dataCallback = callback;
        return () => { dataCallback = undefined; };
      },
      cancelZmodem: () => {},
      startZmodemDragDropUpload: async (_sessionId, _files, uploadCommand) => {
        const token = uploadCommand?.match(/NetcattyRzMissing=([A-Za-z0-9_-]+)/)?.[1];
        assert.ok(token);
        dataCallback?.(`\u001b]1337;NetcattyRzMissing=${token}\u0007`);
        return { success: true };
      },
    },
  });

  assert.equal(originSessionId, "et-session");
  assert.equal(sourceSessionId, undefined);
});

test("remote SSH folder drop to /root reuses the saved host password for sudo SFTP", async () => {
  let openedHost: Host | undefined;
  let openedPath: string | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
    host: { ...host, password: "secret" },
    onOpenSftp: (nextHost, initialPath) => {
      openedHost = nextHost;
      openedPath = initialPath;
    },
    resolveSftpInitialPath: async () => "/root",
    sessionId: "session-1",
    terminalBackend: { writeToSession: () => {} },
  });

  assert.equal(openedPath, "/root");
  assert.equal(openedHost?.sftpSudo, true);
  assert.equal(openedHost?.password, "secret");
  assert.equal(host.sftpSudo, undefined);
});

test("remote SSH folder drop to /root uses a resolved identity username over a stale host username", async () => {
  let openedHost: Host | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
    host: { ...host, username: "root", password: "secret" },
    resolvedLoginUsername: "alice",
    resolvedSudoPassword: "secret",
    onOpenSftp: (nextHost) => {
      openedHost = nextHost;
    },
    resolveSftpInitialPath: async () => "/root",
    sessionId: "session-1",
    terminalBackend: { writeToSession: () => {} },
  });

  assert.equal(openedHost?.sftpSudo, true);
});

test("remote SSH folder drop to /root uses a resolved identity password", async () => {
  let openedHost: Host | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
    host: { ...host, identityId: "id-1" },
    resolvedSudoPassword: "identity-secret",
    onOpenSftp: (nextHost) => {
      openedHost = nextHost;
    },
    resolveSftpInitialPath: async () => "/root",
    sessionId: "session-1",
    terminalBackend: { writeToSession: () => {} },
  });

  assert.equal(openedHost?.sftpSudo, true);
  assert.equal(openedHost?.password, undefined);
  assert.equal(openedHost?.identityId, "id-1");
});

test("folder drop after choosing deploy identity keeps its saved sudo password", async () => {
  const rootHost = { ...host, username: "root", identityId: "root-id" };
  const identity = {
    id: "deploy-id", label: "Deploy", username: "deploy", authMethod: "password" as const,
    password: "deploy-secret", created: 0,
  };
  const sftpHost = resolvePasswordAuthSftpHost(rootHost, [identity], {
    authMethod: "password", username: "deploy", password: "deploy-secret", savedToHost: false,
  });
  let openedHost: Host | undefined;
  await handleRemoteTerminalDropEntries({
    dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
    host: sftpHost,
    resolvedLoginUsername: sftpHost.username,
    resolvedSudoPassword: identity.password,
    onOpenSftp: (nextHost) => { openedHost = nextHost; },
    resolveSftpInitialPath: async () => "/root",
    sessionId: "session-1",
    terminalBackend: { writeToSession: () => {} },
  });
  assert.equal(openedHost?.username, "deploy");
  assert.equal(openedHost?.identityId, "deploy-id");
  assert.equal(openedHost?.sftpSudo, true);
  assert.equal(rootHost.identityId, "root-id");
});

test("remote SSH folder drop to /root fails closed without a saved sudo password", async () => {
  let openedSftp = false;

  await assert.rejects(
    handleRemoteTerminalDropEntries({
      dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
      host,
      onOpenSftp: () => {
        openedSftp = true;
      },
      resolveSftpInitialPath: async () => "/root",
      sessionId: "session-1",
      terminalBackend: { writeToSession: () => {} },
    }),
    TerminalDropNeedsSudoError,
  );

  assert.equal(openedSftp, false);
});

test("remote SSH folder drop to the login home does not enable sudo", async () => {
  let openedHost: Host | undefined;

  await handleRemoteTerminalDropEntries({
    dropEntries: [{ file: null, relativePath: "docs", isDirectory: true }],
    host: { ...host, password: "secret" },
    onOpenSftp: (nextHost) => {
      openedHost = nextHost;
    },
    resolveSftpInitialPath: async () => "/home/alice",
    sessionId: "session-1",
    terminalBackend: { writeToSession: () => {} },
  });

  assert.equal(openedHost?.sftpSudo, undefined);
});

test("remote SSH folder drop refuses to guess a destination when the active shell cwd is unknown", async () => {
  let openedSftp = false;
  let receivedOptions: unknown;

  await assert.rejects(
    handleRemoteTerminalDropEntries({
      dropEntries: [
        {
          file: null,
          relativePath: "docs",
          isDirectory: true,
        },
      ],
      host,
      onOpenSftp: () => {
        openedSftp = true;
      },
      resolveSftpInitialPath: async (options) => {
        receivedOptions = options;
        return undefined;
      },
      sessionId: "session-1",
      terminalBackend: {
        writeToSession: () => {},
      },
    }),
    /Could not determine the active terminal directory/,
  );

  assert.deepEqual(receivedOptions, {
    preferFreshBackend: true,
    requireActiveShellCwd: true,
  });
  assert.equal(openedSftp, false);
});
