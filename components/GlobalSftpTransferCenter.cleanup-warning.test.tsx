import assert from "node:assert/strict";
import test from "node:test";
import { setupTransferCenter } from "./test-support/sftpTransferCenter";

test("global completed rows and expanded folder children show cleanup paths without a failed status", async (t) => {
  const { env, store, render, click } = await setupTransferCenter(t);
  const warning = "Upload completed; remove backup /remote/.netcatty-backup-file.bin manually.";
  const base = {
    fileName: "file.bin", sourcePath: "/local/file.bin", targetPath: "/remote/file.bin",
    sourceConnectionId: "local", targetConnectionId: "remote", direction: "upload" as const,
    status: "completed" as const, totalBytes: 10, transferredBytes: 10, speed: 0,
    startTime: Date.now(), endTime: Date.now(), isDirectory: false,
  };
  store.publishOwner("cleanup-ui", [
    { ...base, id: "warning-file", warning },
    { ...base, id: "warning-folder", fileName: "folder", isDirectory: true },
    { ...base, id: "warning-child", parentTaskId: "warning-folder", warning },
  ]);
  await render();
  await click("[data-section=global-sftp-transfer-toggle]");
  assert.match(env.document.body.textContent ?? "", /Backup cleanup warnings: 1/);
  await click('button[aria-label="Show files"]');
  const notices = env.document.querySelectorAll('[data-section="sftp-transfer-warning"]');
  assert.equal(notices.length, 2);
  for (const notice of notices) assert.equal(notice.textContent, warning);
  assert.equal(env.document.querySelector('[data-transfer-status="failed"]'), null);
  assert.equal(store.getTask("warning-child")?.status, "completed");
  await click("[data-section=global-sftp-transfer-toggle]");
});
