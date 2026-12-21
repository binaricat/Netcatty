import assert from "node:assert/strict";
import test from "node:test";
import { act } from "react";
import { dispatchDomEvent, flushEffects } from "./test-support/renderReactDom";
import { setupTransferCenter } from "./test-support/sftpTransferCenter";

test("resume from another panel is visible while backend verification is pending", async (t) => {
  const { env, store, render } = await setupTransferCenter(t);
  let settleResume!: (result: { success: boolean }) => void;
  let resumeCalls = 0;
  const gate = new Promise<{ success: boolean }>((resolve) => { settleResume = resolve; });
  Object.defineProperty(env.window, "netcatty", { configurable: true, value: {
    resumeTransfer: async () => { resumeCalls += 1; return gate; },
  } });
  store.publishOwner("resume-display-test", [{
    id: "resume-display", fileName: "resume-display.bin",
    sourcePath: "/source.bin", targetPath: "/target.bin",
    sourceConnectionId: "remote", targetConnectionId: "local", direction: "download",
    status: "paused", totalBytes: 1000, transferredBytes: 100, speed: 0,
    startTime: 1, isDirectory: false, resumable: true,
  }]);
  await render();
  const toggle = env.document.querySelector("[data-section=global-sftp-transfer-toggle]");
  assert.ok(toggle);
  await dispatchDomEvent(toggle, new env.window.MouseEvent("click", { bubbles: true }));
  let resumed!: Promise<void>;
  await act(async () => { resumed = store.resume("resume-display"); });
  try {
    await flushEffects();
    assert.equal(resumeCalls, 1);
    const row = env.document.querySelector('[role=progressbar][aria-label="resume-display.bin"]')?.closest('[data-transfer-status]');
    assert.ok(row);
    assert.match(row.textContent ?? "", /Reconnecting and resuming/);
    assert.equal(row.querySelector('button[aria-label="Resume"]'), null);
  } finally {
    await act(async () => { settleResume({ success: true }); await resumed; });
    await dispatchDomEvent(toggle, new env.window.MouseEvent("click", { bubbles: true }));
    await flushEffects();
  }
});
