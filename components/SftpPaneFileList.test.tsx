import test from "node:test";
import assert from "node:assert/strict";

import type { SftpFileEntry } from "../types.ts";
import {
  formatSftpUploadTargetName,
  getSftpCurrentDirUploadFilesLabelKey,
  getSftpCurrentDirUploadFolderLabelKey,
  getSftpListUploadSubdirectoryTarget,
  getSftpTreeUploadFilesTargetPath,
  getSftpTreeUploadSubdirectoryTarget,
  hasExternalDropData,
  hasExternalFileTransfer,
  MAX_SFTP_UPLOAD_TARGET_LABEL_LENGTH,
  resolveSftpDropTargetPath,
  shouldShowSftpUploadFolderMenu,
  shouldShowSftpUploadFilesMenu,
} from "./sftp/sftpUploadMenu.ts";

const baseEntry: SftpFileEntry = {
  name: "notes.txt",
  type: "file",
  size: 1,
  sizeFormatted: "1 B",
  lastModified: 1,
  lastModifiedFormatted: "now",
};

test("upload file menu is shown only for remote panes with a picker upload handler", () => {
  assert.equal(shouldShowSftpUploadFilesMenu({ isLocal: false, hasFileListUpload: true }), true);
  assert.equal(shouldShowSftpUploadFilesMenu({ isLocal: true, hasFileListUpload: true }), false);
  assert.equal(shouldShowSftpUploadFilesMenu({ isLocal: false, hasFileListUpload: false }), false);
});

test("upload folder menu is shown only for remote panes with a folder upload handler", () => {
  assert.equal(shouldShowSftpUploadFolderMenu({ isLocal: false, hasFolderUpload: true }), true);
  assert.equal(shouldShowSftpUploadFolderMenu({ isLocal: true, hasFolderUpload: true }), false);
  assert.equal(shouldShowSftpUploadFolderMenu({ isLocal: false, hasFolderUpload: false }), false);
});

test("directory row upload resolves subdirectory target with bounded display label", () => {
  const longName = "a-very-long-folder-name-that-should-not-expand-the-context-menu";
  const directoryEntry: SftpFileEntry = {
    ...baseEntry,
    name: longName,
    type: "directory",
  };

  const target = getSftpListUploadSubdirectoryTarget(directoryEntry, "/home/app");
  assert.ok(target);
  assert.equal(target.targetPath, `/home/app/${longName}`);
  assert.ok(target.displayName.length <= MAX_SFTP_UPLOAD_TARGET_LABEL_LENGTH);
  assert.ok(target.displayName.endsWith("…"));
  assert.equal(getSftpCurrentDirUploadFilesLabelKey(true), "sftp.context.uploadFilesToCurrentDir");
  assert.equal(getSftpCurrentDirUploadFolderLabelKey(true), "sftp.context.uploadFolderToCurrentDir");
});

test("root directory subdirectory row resolves /<name> cleanly while current dir remains unambiguous", () => {
  const etcEntry: SftpFileEntry = {
    ...baseEntry,
    name: "etc",
    type: "directory",
  };

  assert.deepEqual(getSftpListUploadSubdirectoryTarget(etcEntry, "/"), {
    targetPath: "/etc",
    displayName: "etc",
  });
  assert.equal(formatSftpUploadTargetName("etc"), "etc");
  assert.equal(formatSftpUploadTargetName("中文📦归档", 4), "中文📦…");
});

test("file row and synthetic parent row have no subdirectory upload target", () => {
  const parentEntry: SftpFileEntry = { ...baseEntry, name: "..", type: "directory" };
  assert.equal(getSftpListUploadSubdirectoryTarget(baseEntry, "/home/app"), null);
  assert.equal(getSftpListUploadSubdirectoryTarget(parentEntry, "/home/app"), null);
  assert.equal(getSftpCurrentDirUploadFilesLabelKey(false), "sftp.context.uploadFiles");
  assert.equal(getSftpCurrentDirUploadFolderLabelKey(false), "sftp.context.uploadFolder");
});

test("tree directory row and nested file row resolve distinct subdirectory upload targets", () => {
  const directoryEntry: SftpFileEntry = {
    ...baseEntry,
    name: "logs",
    type: "directory",
  };

  assert.equal(getSftpTreeUploadFilesTargetPath(directoryEntry, "/var/logs"), "/var/logs");
  assert.deepEqual(getSftpTreeUploadSubdirectoryTarget(directoryEntry, "/var/logs", "/var"), {
    targetPath: "/var/logs",
    displayName: "logs",
  });

  assert.equal(getSftpTreeUploadFilesTargetPath(baseEntry, "/var/logs/app.log"), "/var/logs");
  assert.equal(getSftpTreeUploadSubdirectoryTarget(baseEntry, "/var/logs/app.log", "/var/logs"), null);

  assert.deepEqual(getSftpTreeUploadSubdirectoryTarget(baseEntry, "/var/logs/app.log", "/"), {
    targetPath: "/var/logs",
    displayName: "logs",
  });
});

test("drop target path resolver and external drop data helpers handle root, subfolders, and files-only drops", () => {
  assert.equal(resolveSftpDropTargetPath({ currentPath: "/" }), "/");
  assert.equal(resolveSftpDropTargetPath({ currentPath: "/", dragOverEntry: "etc" }), "/etc");
  assert.equal(resolveSftpDropTargetPath({ currentPath: "/", dragOverNodePath: "/var/log" }), "/var/log");
  assert.equal(resolveSftpDropTargetPath({}), null);

  assert.equal(
    hasExternalDropData({ items: [] as unknown as DataTransferItemList, files: [{}] as unknown as FileList }),
    true,
  );
  assert.equal(
    hasExternalDropData({ items: [{ kind: "file" }] as unknown as DataTransferItemList, files: [] as unknown as FileList }),
    true,
  );
  assert.equal(
    hasExternalDropData({ items: [{ kind: "string" }] as unknown as DataTransferItemList, files: [] as unknown as FileList }),
    false,
  );
  assert.equal(
    hasExternalDropData({ items: [] as unknown as DataTransferItemList, files: [] as unknown as FileList }),
    false,
  );
  assert.equal(
    hasExternalFileTransfer({ types: [], files: [{}] as unknown as FileList }),
    true,
  );
  assert.equal(
    hasExternalFileTransfer({ types: ["Files"], files: [] as unknown as FileList }),
    true,
  );
  assert.equal(
    hasExternalFileTransfer({ types: ["text/plain"], files: [] as unknown as FileList }),
    false,
  );
});
