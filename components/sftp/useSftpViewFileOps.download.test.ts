import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { act, create, type ReactTestRenderer } from "react-test-renderer";
import type { SftpFileEntry } from "../../types";
import type { SftpStateApi } from "../../application/state/useSftpState";
import { useSftpViewFileOps } from "./hooks/useSftpViewFileOps";
import {
  STORAGE_KEY_SFTP_DEFAULT_DOWNLOAD_DIR,
  STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR,
} from "../../infrastructure/config/storageKeys";

const file = (
  name: string, size: number, type: SftpFileEntry["type"] = "file",
  linkTarget?: SftpFileEntry["linkTarget"],
): SftpFileEntry => ({
  name, size, type, linkTarget, lastModified: 0, sizeFormatted: "", lastModifiedFormatted: "",
});

test("single and batch downloads route by current remote type and size", async () => {
  const globals = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  const previousAct = globals.IS_REACT_ACT_ENVIRONMENT;
  globals.IS_REACT_ACT_ENVIRONMENT = true;

  const current = new Map<string, SftpStatResult>([
    ["/remote/smaller", { name: "smaller", size: 50_000, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/larger", { name: "larger", size: 50_000, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/became-dir", { name: "became-dir", size: 0, sizeKnown: true, type: "directory", lastModified: 0 }],
    ["/remote/became-file", { name: "became-file", size: 12, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/changes-in-picker", { name: "changes-in-picker", size: 15, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/type-changes-in-picker", { name: "type-changes-in-picker", size: 15, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/statless", { name: "statless", size: 0, sizeKnown: false, type: "file", lastModified: 0 }],
    ["/remote/file-link", { name: "file-link", size: 9, sizeKnown: true, type: "symlink", lastModified: 0 }],
    ["/remote/dir-link", { name: "dir-link", size: 9, sizeKnown: true, type: "symlink", lastModified: 0 }],
  ]);
  const downloads: Array<{ sourcePath: string; totalBytes?: number; isDirectory: boolean }> = [];
  const packedCalls: Array<{ remoteDirectory: string; localDirectory: string; names: string[] }> = [];
  let packedStatus: "completed" | "unsupported" = "unsupported";
  let saveCalls = 0;
  let directoryCalls = 0;
  let onSave: (name: string) => void = () => undefined;
  const connection = { id: "conn-1", hostId: "host-1", hostLabel: "Host", currentPath: "/remote", isLocal: false };
  const pane = { connection, filenameEncoding: "auto" };
  const sftpRef = { current: {
    leftPane: pane, rightPane: pane,
    joinPath: (parent: string, name: string) => `${parent}/${name}`,
    tryPackedDownload: async (request: { remoteDirectory: string; localDirectory: string; names: string[] }) => {
      packedCalls.push(request);
      return packedStatus;
    },
    downloadToLocal: async (params: { sourcePath: string; totalBytes?: number; isDirectory: boolean }) => {
      downloads.push(params);
      return "completed";
    },
  } as unknown as SftpStateApi };
  let ops: ReturnType<typeof useSftpViewFileOps> | undefined;
  let renderer: ReactTestRenderer | undefined;
  function Probe() {
    ops = useSftpViewFileOps({
      sftpRef,
      behaviorRef: { current: "" },
      autoSyncRef: { current: false },
      getOpenerForFileRef: { current: () => null },
      setOpenerForExtension: () => undefined,
      t: (key) => key,
      showSaveDialog: async (name) => { saveCalls++; onSave(name); return `/downloads/${name}`; },
      selectDirectory: async () => { directoryCalls++; return "/downloads"; },
      getSftpIdForConnection: () => "sftp-1",
      statSftp: async (_id, path) => current.get(path) ?? null as unknown as SftpStatResult,
      listSftp: async (_id, parent) => {
        assert.equal(parent, "/remote");
        return [
          { name: "file-link", type: "symlink", linkTarget: "file", size: "9 bytes", lastModified: "" },
          { name: "dir-link", type: "symlink", linkTarget: "directory", size: "9 bytes", lastModified: "" },
        ];
      },
    });
    return null;
  }

  try {
    await act(async () => { renderer = create(React.createElement(Probe)); });
    const single = ops!.onDownloadFileLeft as unknown as (entry: SftpFileEntry) => Promise<void>;
    const batch = ops!.onDownloadFilesLeft as unknown as (entries: SftpFileEntry[], fullPaths?: string[]) => Promise<void>;

    await act(async () => { await single(file("smaller", 100_000)); });
    await act(async () => { await single(file("larger", 25_000)); });
    assert.deepEqual(downloads.map(({ totalBytes }) => totalBytes), [50_000, 50_000]);
    assert.equal(saveCalls, 2, "save dialog still opens for every single-file download");

    onSave = (name) => {
      if (name === "changes-in-picker") current.set("/remote/changes-in-picker", {
        name, size: 30, sizeKnown: true, type: "file", lastModified: 0,
      });
      if (name === "type-changes-in-picker") current.set("/remote/type-changes-in-picker", {
        name, size: 0, sizeKnown: true, type: "directory", lastModified: 0,
      });
    };
    await act(async () => { await single(file("changes-in-picker", 100)); });
    assert.equal(downloads.at(-1)?.totalBytes, 30, "size is checked again after Save As");
    assert.equal(packedCalls.length, 0, "single regular files bypass archive download");
    const countBeforeTypeChange = downloads.length;
    await act(async () => { await single(file("type-changes-in-picker", 100)); });
    assert.equal(downloads.length, countBeforeTypeChange, "type changes during Save As abort the transfer");
    const countBeforeMissing = saveCalls;
    await act(async () => { await single(file("missing", 100_000)); });
    assert.equal(saveCalls, countBeforeMissing, "missing source never opens Save As");

    await act(async () => { await single(file("statless", 100_000)); });
    assert.equal(downloads.at(-1)?.totalBytes, undefined, "stat-less SCP does not use listed size");
    await act(async () => { await single(file("file-link", 9, "symlink", "directory")); });
    assert.equal(downloads.at(-1)?.isDirectory, false);
    assert.equal(downloads.at(-1)?.totalBytes, undefined, "link node size is not file size");

    await act(async () => { await single(file("became-dir", 100_000)); });
    assert.equal(downloads.at(-1)?.isDirectory, true);
    assert.equal(directoryCalls, 1);

    await act(async () => {
      await batch([
        file("became-file", 0, "directory"),
        file("missing", 100_000),
        file("dir-link", 9, "symlink", "file"),
      ]);
    });
    assert.equal(directoryCalls, 2, "batch chooses one directory");
    const becameFile = downloads.find(({ sourcePath }) => sourcePath === "/remote/became-file");
    assert.equal(becameFile?.isDirectory, false);
    assert.equal(becameFile?.totalBytes, 12);
    assert.equal(downloads.find(({ sourcePath }) => sourcePath === "/remote/dir-link")?.isDirectory, true);
    assert.equal(downloads.some(({ sourcePath }) => sourcePath === "/remote/missing"), false);

    // A successful tar stream handles the selected roots in one operation. In tree
    // view, use their captured parent rather than the browsing pane's current path.
    packedStatus = "completed";
    const oldNormalCount = downloads.length;
    const oldPackedCount = packedCalls.length;
    await act(async () => { await batch([file("one", 10), file("two", 0, "directory")],
      ["/remote/nested/one", "/remote/nested/two"]); });
    assert.equal(packedCalls.length, oldPackedCount + 1);
    assert.deepEqual(packedCalls.at(-1)?.names, ["one", "two"]);
    assert.equal(packedCalls.at(-1)?.remoteDirectory, "/remote/nested");
    assert.equal(packedCalls.at(-1)?.localDirectory, "/downloads");
    await act(async () => { await single(file("became-dir", 0, "directory")); });
    assert.deepEqual(packedCalls.at(-1)?.names, ["became-dir"]);
    assert.equal(downloads.length, oldNormalCount, "completed archives never rerun ordinary SFTP");
  } finally {
    await act(async () => { renderer?.unmount(); });
    globals.IS_REACT_ACT_ENVIRONMENT = previousAct;
  }
});

test("duplicate-name downloads keep captured paths and stop when the source connection changes", async () => {
  const globals = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  const previousAct = globals.IS_REACT_ACT_ENVIRONMENT;
  globals.IS_REACT_ACT_ENVIRONMENT = true;
  const makePane = (id: string, currentPath = "/original") => ({
    connection: { id, hostId: id, hostLabel: id, currentPath, isLocal: false },
    filenameEncoding: "auto",
  });
  const downloads: Array<{ sourcePath: string; sftpId: string; connectionId: string }> = [];
  const sftpRef = { current: {
    leftPane: makePane("server-a"), rightPane: makePane("server-a"),
    joinPath: (parent: string, name: string) => `${parent}/${name}`,
    downloadToLocal: async (params: { sourcePath: string; sftpId: string; connectionId: string }) => {
      downloads.push(params);
      return "completed";
    },
  } as unknown as SftpStateApi };
  let saveCount = 0;
  let switchConnection = true;
  let ops: ReturnType<typeof useSftpViewFileOps> | undefined;
  let renderer: ReactTestRenderer | undefined;
  function Probe() {
    ops = useSftpViewFileOps({
      sftpRef,
      behaviorRef: { current: "" },
      autoSyncRef: { current: false },
      getOpenerForFileRef: { current: () => null },
      setOpenerForExtension: () => undefined,
      t: (key) => key,
      showSaveDialog: async (name) => {
        if (++saveCount === 1) {
          sftpRef.current = {
            ...sftpRef.current,
            leftPane: makePane(switchConnection ? "server-b" : "server-a", "/another") as unknown as SftpStateApi["leftPane"],
          };
        }
        return `/downloads/${saveCount}/${name}`;
      },
      selectDirectory: async () => "/downloads",
      getSftpIdForConnection: (id) => `sftp-${id}`,
      statSftp: async () => ({ name: "same", size: 1, sizeKnown: true, type: "file", lastModified: 0 }),
      listSftp: async () => [],
    });
    return null;
  }
  try {
    await act(async () => { renderer = create(React.createElement(Probe)); });
    const batch = ops!.onDownloadFilesLeft as unknown as (entries: SftpFileEntry[], fullPaths?: string[]) => Promise<void>;
    await act(async () => { await batch([file("same", 1), file("same", 1)], ["/a/same", "/b/same"]); });
    assert.deepEqual(downloads.map(({ sourcePath, sftpId, connectionId }) => ({ sourcePath, sftpId, connectionId })), [
      { sourcePath: "/a/same", sftpId: "sftp-server-a", connectionId: "server-a" },
    ], "switching servers during the first picker must not retarget the second item");
    assert.equal(saveCount, 1);

    downloads.length = 0;
    saveCount = 0;
    switchConnection = false;
    sftpRef.current = { ...sftpRef.current, leftPane: makePane("server-a") as unknown as SftpStateApi["leftPane"] };
    await act(async () => { await batch([file("README", 1), file("readme", 1)]); });
    assert.deepEqual(downloads.map(({ sourcePath }) => sourcePath), ["/original/README", "/original/readme"],
      "case-colliding list selections retain their original directory while choosing destinations");
  } finally {
    await act(async () => { renderer?.unmount(); });
    globals.IS_REACT_ACT_ENVIRONMENT = previousAct;
  }
});

test("download dialogs remember confirmed choices without changing settings or remembering uploads", async () => {
  const globals = globalThis as typeof globalThis & {
    IS_REACT_ACT_ENVIRONMENT?: boolean;
    localStorage?: Storage;
  };
  const previousAct = globals.IS_REACT_ACT_ENVIRONMENT;
  const hadLocalStorage = Object.prototype.hasOwnProperty.call(globals, "localStorage");
  const previousLocalStorage = globals.localStorage;
  const previousWindow = Object.getOwnPropertyDescriptor(globals, "window");
  Object.defineProperty(globals, "window", { configurable: true, value: { confirm: () => true } });
  globals.IS_REACT_ACT_ENVIRONMENT = true;
  const store = new Map<string, string>();
  Object.defineProperty(globals, "localStorage", {
    configurable: true,
    writable: true,
    value: {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => { store.set(key, String(value)); },
      removeItem: (key: string) => { store.delete(key); },
      clear: () => store.clear(),
      key: () => null,
      get length() { return store.size; },
    } as Storage,
  });

  const types = new Map<string, SftpStatResult>([
    ["/remote/a.txt", { name: "a.txt", size: 1, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/b.txt", { name: "b.txt", size: 1, sizeKnown: true, type: "file", lastModified: 0 }],
    ["/remote/dir", { name: "dir", size: 0, sizeKnown: true, type: "directory", lastModified: 0 }],
  ]);
  const saveOptions: unknown[] = [];
  const directoryOptions: unknown[] = [];
  let saveResult: string | null | undefined;
  let directoryResult: string | null = "/picked-folder";
  let directoryResults: string[] = [];
  let packedConflict = false;
  const connection = { id: "conn-1", hostId: "host-1", hostLabel: "Host", currentPath: "/remote", isLocal: false };
  const pane = { connection, filenameEncoding: "auto" };
  const sftpRef = { current: {
    leftPane: pane, rightPane: pane,
    joinPath: (parent: string, name: string) => `${parent}/${name}`,
    tryPackedDownload: async () => {
      if (packedConflict) {
        packedConflict = false;
        return "conflict";
      }
      return "regular";
    },
    downloadToLocal: async () => "completed",
    uploadExternalFolderPath: async () => [],
  } as unknown as SftpStateApi };
  let ops: ReturnType<typeof useSftpViewFileOps> | undefined;
  let renderer: ReactTestRenderer | undefined;
  function Probe() {
    ops = useSftpViewFileOps({
      sftpRef,
      behaviorRef: { current: "" },
      autoSyncRef: { current: false },
      getOpenerForFileRef: { current: () => null },
      setOpenerForExtension: () => undefined,
      t: (key) => key,
      showSaveDialog: async (name, _filters, options) => {
        saveOptions.push(options);
        return saveResult === undefined ? `/picked/${name}` : saveResult;
      },
      selectDirectory: async (_title, _defaultPath, options) => {
        directoryOptions.push(options);
        return directoryResults.length ? directoryResults.shift()! : directoryResult;
      },
      getSftpIdForConnection: () => "sftp-1",
      statSftp: async (_id, path) => types.get(path) ?? null as unknown as SftpStatResult,
      listSftp: async () => [],
    });
    return null;
  }

  try {
    await act(async () => { renderer = create(React.createElement(Probe)); });
    const single = ops!.onDownloadFileLeft as unknown as (entry: SftpFileEntry) => Promise<void>;
    const batch = ops!.onDownloadFilesLeft as unknown as (entries: SftpFileEntry[]) => Promise<void>;

    await act(async () => { await single(file("a.txt", 1)); });
    assert.deepEqual(saveOptions.at(-1), { fallbackDirectory: "downloads" },
      "unset preference falls back to the system Downloads folder");
    assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "/picked", "Save As remembers the parent directory");
    await act(async () => { await single(file("b.txt", 1)); });
    assert.deepEqual(saveOptions.at(-1), { preferredDirectory: "/picked", fallbackDirectory: "downloads" },
      "the next Save As opens in the last chosen folder");

    store.delete(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR);
    store.set(STORAGE_KEY_SFTP_DEFAULT_DOWNLOAD_DIR, "/home/me/server-files");
    const configured = { preferredDirectory: "/home/me/server-files", fallbackDirectory: "downloads" };
    await act(async () => { await single(file("a.txt", 1)); });
    assert.deepEqual(saveOptions.at(-1), configured, "Save As opens in the configured folder");
    const remembered = (preferredDirectory: string) => ({
      preferredDirectory, secondaryDirectory: "/home/me/server-files", fallbackDirectory: "downloads",
    });
    await act(async () => { await single(file("dir", 0, "directory")); });
    assert.deepEqual(directoryOptions.at(-1), remembered("/picked"), "folder downloads prefer the last Save As folder");
    assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "/picked-folder");
    directoryResult = "/picked-batch";
    await act(async () => { await batch([file("a.txt", 1), file("b.txt", 1)]); });
    assert.deepEqual(directoryOptions.at(-1), remembered("/picked-folder"), "multi-select prefers the last folder pick");
    assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "/picked-batch");

    packedConflict = true;
    directoryResults = ["/initial-retry", "/picked-retry"];
    await act(async () => { await single(file("dir", 0, "directory")); });
    assert.deepEqual(directoryOptions.slice(-2), [remembered("/picked-batch"), remembered("/initial-retry")],
      "packed-download retries see the preceding confirmed folder");
    assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "/picked-retry");

    for (const cancelled of [null, ""]) {
      saveResult = cancelled;
      directoryResult = cancelled;
      await act(async () => {
        await single(file("a.txt", 1));
        await single(file("dir", 0, "directory"));
        await batch([file("a.txt", 1), file("b.txt", 1)]);
      });
      assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "/picked-retry", "cancelled or empty picks preserve memory");
    }

    directoryResult = "/upload-only";
    await act(async () => { await ops!.onUploadExternalFolderLeft(); });
    assert.equal(directoryOptions.at(-1), undefined, "upload picker receives no download directory hints");
    assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "/picked-retry", "uploads do not change download memory");

    saveResult = "C:\\picked\\a.txt";
    await act(async () => { await single(file("a.txt", 1)); });
    assert.deepEqual(saveOptions.at(-1), remembered("/picked-retry"));
    assert.equal(store.get(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR), "C:\\picked", "Save As handles Windows parent paths");
    assert.equal(store.get(STORAGE_KEY_SFTP_DEFAULT_DOWNLOAD_DIR), "/home/me/server-files", "the Settings default is preserved");
  } finally {
    await act(async () => { renderer?.unmount(); });
    globals.IS_REACT_ACT_ENVIRONMENT = previousAct;
    if (previousWindow) Object.defineProperty(globals, "window", previousWindow);
    else Reflect.deleteProperty(globals, "window");
    if (hadLocalStorage) {
      Object.defineProperty(globals, "localStorage", { configurable: true, writable: true, value: previousLocalStorage });
    } else {
      delete (globals as { localStorage?: Storage }).localStorage;
    }
  }
});
