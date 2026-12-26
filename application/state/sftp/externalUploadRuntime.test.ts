import test from "node:test";
import assert from "node:assert/strict";

import { uploadLocalFoldersProgressively } from "../../../lib/progressiveFolderUpload";
import { UploadController, uploadEntriesDirect, type UploadConfig } from "../../../lib/uploadService";
import {
  cancelExternalUploadRuntime,
  getExternalUploadController,
  registerExternalUploadController,
  registerExternalUploadTask,
  resetExternalUploadRuntimeForTests,
  unregisterExternalUploadController,
} from "./externalUploadRuntime";

test("external upload controls survive their originating panel unmount", async (t) => {
  resetExternalUploadRuntimeForTests();
  t.after(resetExternalUploadRuntimeForTests);

  const cancelled: string[] = [];
  const controller = new UploadController();
  controller.setBridge({
    mkdirSftp: async () => {},
    cancelTransfer: async (transferId) => {
      cancelled.push(transferId);
    },
  });
  controller.addActiveTransfer("child-1");

  registerExternalUploadController("folder-1", controller);
  registerExternalUploadController("child-1", controller);

  // A React panel unmount does not unregister process-level upload controls.
  assert.equal(getExternalUploadController("folder-1"), controller);
  await cancelExternalUploadRuntime("folder-1");
  assert.equal(controller.isCancelled(), true);
  assert.deepEqual(cancelled, ["child-1"]);

  unregisterExternalUploadController(controller);
  assert.equal(getExternalUploadController("folder-1"), undefined);
  assert.equal(getExternalUploadController("child-1"), undefined);
});

for (const selectedFile of ["a.bin", "c.bin"]) {
  test(`cancelling independent ${selectedFile} preserves its active and queued upload siblings`, async (t) => {
    resetExternalUploadRuntimeForTests();
    t.after(resetExternalUploadRuntimeForTests);
    const controller = new UploadController();
    const cancelled: string[] = [];
    const stagedCancelled: string[] = [];
    const ids = new Map<string, string>();
    const pending = new Map<string, (cancelled?: boolean) => void>();
    const started: string[] = [];
    const upload = uploadEntriesDirect(
      ["a.bin", "b.bin", "c.bin"].map((name) => ({
        file: null, relativePath: name, isDirectory: false, localPath: `/local/${name}`, size: 8,
      })),
      {
        targetPath: "/remote", sftpId: "fixture", isLocal: false,
        fileTransferConcurrency: 2, joinPath: (base, name) => `${base}/${name}`,
        callbacks: {
          onTaskCreated: (task) => {
            ids.set(task.fileName, task.id);
            registerExternalUploadController(task.id, controller, "file");
          },
        },
        bridge: {
          mkdirSftp: async () => {},
          cancelStagedUploadFile: async (id) => { stagedCancelled.push(id); },
          cancelTransfer: async (id) => { cancelled.push(id); pending.get(id)?.(true); },
          startStreamTransfer: ({ transferId, sourcePath }) => new Promise((resolve) => {
            started.push(sourcePath);
            pending.set(transferId, (cancelled = false) => resolve({ transferId, cancelled }));
          }),
        },
      },
      controller,
    );
    t.after(async () => {
      await controller.cancel();
      for (const finish of pending.values()) finish(true);
      await upload;
    });
    await new Promise(setImmediate);
    assert.deepEqual(started, ["/local/a.bin", "/local/b.bin"]);
    const selectedId = ids.get(selectedFile)!;
    await cancelExternalUploadRuntime(selectedId);
    assert.deepEqual(cancelled, [selectedId]);
    assert.deepEqual(stagedCancelled, [selectedId]);
    assert.equal(controller.isCancelled(), false);
    await new Promise(setImmediate);
    assert.deepEqual(started, selectedFile === "a.bin"
      ? ["/local/a.bin", "/local/b.bin", "/local/c.bin"]
      : ["/local/a.bin", "/local/b.bin"]);
    for (const [id, finish] of pending) if (id !== selectedId) finish();
    const results = (await upload).sort((a, b) => a.fileName.localeCompare(b.fileName));
    assert.deepEqual(results, ["a.bin", "b.bin", "c.bin"].map((fileName) => (
      fileName === selectedFile
        ? { fileName, success: false, cancelled: true }
        : { fileName, success: true }
    )));
  });
}

for (const progressive of [false, true]) {
  test(`cancelling a folder child preserves queued siblings (progressive=${progressive})`, async (t) => {
    t.after(resetExternalUploadRuntimeForTests);
    const controller = new UploadController();
    const entries = ["a", "b", "c"].map(name => ({
      file: null, relativePath: `docs/${name}`, localPath: `/local/docs/${name}`,
      isDirectory: false, type: "file" as const, size: 1, lastModified: 1,
    }));
    const stopped: string[] = [];
    const completed: string[] = [];
    const ids = new Map<string, string>();
    const config = {
      targetPath: "/remote", sftpId: "fixture", isLocal: false, fileTransferConcurrency: 1,
      joinPath: (base, name) => `${base}/${name}`,
      callbacks: {
        onTaskCreated(task) {
          registerExternalUploadTask(task, controller);
          ids.set(task.fileName, task.id);
        },
        onTaskCompleted: id => completed.push(id),
      },
      bridge: {
        mkdirSftp: async () => {},
        cancelTransfer: async id => { stopped.push(id); },
        startStreamTransfer: async ({ transferId, sourcePath }) => {
          if (sourcePath.endsWith("/a")) await cancelExternalUploadRuntime(transferId);
          return { transferId, cancelled: stopped.includes(transferId) };
        },
      },
    } satisfies UploadConfig;
    const results = progressive
      ? await uploadLocalFoldersProgressively([{ name: "docs", localPath: "/local/docs" }], {
          ...config,
          listLocalTree: async (_, options) => { options?.onEntries?.(entries); return []; },
        }, controller)
      : await uploadEntriesDirect(entries, config, controller);
    assert.equal(controller.isCancelled(), false);
    assert.deepEqual(stopped, [ids.get("docs/a")]);
    assert.deepEqual(results.filter(row => row.cancelled).map(row => row.fileName), ["docs/a"]);
    assert.deepEqual(results.filter(row => row.success).map(row => row.fileName), ["docs/b", "docs/c"]);
    assert.ok(completed.includes(ids.get("docs")!));
  });
}

for (const progressive of [false, true]) {
  test(`cancelling one folder preserves other roots in the drop (progressive=${progressive})`, async (t) => {
    t.after(resetExternalUploadRuntimeForTests);
    const controller = new UploadController();
    const entries = ["docs/a", "docs/b", "images/c"].map(relativePath => ({
      file: null, relativePath, localPath: `/local/${relativePath}`,
      isDirectory: false, type: "file" as const, size: 1, lastModified: 1,
    }));
    const started: string[] = [];
    const stopped: string[] = [];
    const completed: string[] = [];
    const cancelled: string[] = [];
    const ids = new Map<string, string>();
    const config = {
      targetPath: "/remote", sftpId: "fixture", isLocal: false, fileTransferConcurrency: 1,
      joinPath: (base, name) => `${base}/${name}`,
      callbacks: {
        onTaskCreated(task) {
          registerExternalUploadTask(task, controller);
          ids.set(task.fileName, task.id);
        },
        onTaskCompleted: id => completed.push(id),
        onTaskCancelled: id => cancelled.push(id),
      },
      bridge: {
        mkdirSftp: async () => {},
        cancelTransfer: async id => { stopped.push(id); },
        startStreamTransfer: async ({ transferId, sourcePath }) => {
          started.push(sourcePath);
          if (sourcePath.endsWith("/a")) await cancelExternalUploadRuntime(ids.get("docs")!);
          return { transferId, cancelled: stopped.includes(transferId) };
        },
      },
    } satisfies UploadConfig;
    if (progressive) {
      await uploadLocalFoldersProgressively(["docs", "images"].map(name => ({ name, localPath: `/local/${name}` })), {
        ...config,
        listLocalTree: async (root, options) => {
          options.onEntries?.(entries.filter(entry => entry.localPath.startsWith(root + "/")));
          if (root.endsWith("/docs")) {
            // Keep discovery open until the first stream has cancelled this folder.
            await new Promise(setImmediate);
            assert.ok(options.abortSignal?.aborted);
            throw new Error("Drop scan cancelled");
          }
          assert.equal(options.abortSignal?.aborted, false);
          return [];
        },
      }, controller);
    } else {
      await uploadEntriesDirect(entries, config, controller);
    }
    assert.deepEqual(started, ["/local/docs/a", "/local/images/c"]);
    assert.deepEqual(stopped, [ids.get("docs/a")]);
    assert.equal(controller.isCancelled(), false);
    assert.ok(cancelled.includes(ids.get("docs")!));
    assert.ok(!completed.includes(ids.get("docs")!));
    assert.ok(completed.includes(ids.get("images")!));
  });
}
