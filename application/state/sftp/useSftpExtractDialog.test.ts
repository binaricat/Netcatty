import assert from "node:assert/strict";
import test, { after } from "node:test";
import React from "react";
import { act, create, type ReactTestRenderer } from "react-test-renderer";
import type { SftpExtractRequest } from "../../../domain/sftpArchive";
import { useSftpExtractDialog } from "./useSftpExtractDialog";

const environment = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
const previous = environment.IS_REACT_ACT_ENVIRONMENT;
environment.IS_REACT_ACT_ENVIRONMENT = true;
after(() => { environment.IS_REACT_ACT_ENVIRONMENT = previous; });

type Params = Parameters<typeof useSftpExtractDialog>[0];

async function mount(overrides: Partial<Params> = {}) {
  let params: Params = {
    paneId: "pane-1", connectionId: "conn-1", isActive: true, t: (key) => key,
    onExtract: async () => ({ success: true }), onExtracted: () => {}, onHiddenFailure: () => {}, ...overrides,
  };
  let current!: ReturnType<typeof useSftpExtractDialog>;
  function Probe() { current = useSftpExtractDialog(params); return null; }
  let renderer!: ReactTestRenderer;
  await act(async () => { renderer = create(React.createElement(Probe)); });
  return {
    get value() { return current; },
    async update(changes: Partial<Params>) {
      params = { ...params, ...changes };
      await act(async () => { renderer.update(React.createElement(Probe)); });
    },
    async unmount() { await act(async () => { renderer.unmount(); }); },
  };
}

test("extract dialog asks before replacing files, and an edit takes that back", async (t) => {
  const requests: SftpExtractRequest[] = [];
  let extracted = 0;
  const harness = await mount({
    onExtract: async (request) => {
      requests.push(request);
      return request.overwrite ? { success: true } : { success: false, code: "EEXIST" };
    },
    onExtracted: () => { extracted += 1; },
  });
  t.after(() => harness.unmount());
  await act(async () => { harness.value.open("/srv/dist.zip", "dist.zip"); });
  assert.equal(harness.value.state?.folder, "/srv/dist");
  await act(async () => { await harness.value.submit(true); });
  assert.equal(requests.length, 0, "replacing is unavailable before a conflict");
  await act(async () => { await harness.value.submit(); });
  assert.equal(harness.value.state?.confirmOverwrite, true);
  await act(async () => { await harness.value.submit(); });
  assert.equal(requests.length, 1, "Enter must not confirm replacing files");
  await act(async () => { harness.value.setFolder("other"); });
  assert.equal(harness.value.state?.confirmOverwrite, false);
  await act(async () => { await harness.value.submit(); });
  await act(async () => { await harness.value.submit(true); });
  assert.deepEqual(requests.map((r) => [r.targetDir, r.overwrite]), [["/srv/dist", false], ["/srv/other", false], ["/srv/other", true]]);
  assert.equal(extracted, 1);
  assert.equal(harness.value.state, null);
});

test("extract dialog reports bad folders and failures, and closes with its connection", async (t) => {
  const harness = await mount({ onExtract: async () => { throw new Error("unzip is not installed"); } });
  t.after(() => harness.unmount());
  await act(async () => { harness.value.open("/srv/dist.zip", "dist.zip"); });
  await act(async () => { harness.value.setFolder("~/app"); });
  await act(async () => { await harness.value.submit(); });
  assert.equal(harness.value.state?.error, "sftp.extractTo.invalidFolder");
  await act(async () => { harness.value.setFolder("/srv/app"); });
  await act(async () => { await harness.value.submit(); });
  assert.equal(harness.value.state?.error, "unzip is not installed");
  assert.equal(harness.value.state?.busy, false);
  await harness.update({ connectionId: "conn-2" });
  assert.equal(harness.value.state, null);
});

test("the result is not lost when a tab switch has closed the dialog", async (t) => {
  const failures: string[][] = [];
  let extracted = 0;
  const outcomes: Array<() => Promise<{ success: boolean; code?: string }>> = [
    async () => { throw new Error("disk full"); },
    async () => ({ success: false, code: "EEXIST" }),
    async () => ({ success: true }),
  ];
  for (const outcome of outcomes) {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const harness = await mount({
      onExtract: () => gate.then(outcome),
      onExtracted: () => { extracted += 1; },
      onHiddenFailure: (fileName, message) => { failures.push([fileName, message]); },
    });
    t.after(() => harness.unmount());
    await act(async () => { harness.value.open("/srv/dist.zip", "dist.zip"); });
    let pending!: Promise<void>;
    await act(async () => { pending = harness.value.submit(); });
    await harness.update({ isActive: false });
    assert.equal(harness.value.state, null);
    await act(async () => { release(); await pending; });
    assert.equal(extracted, 0, "a hidden tab must not be reloaded through the active one");
    await harness.update({ connectionId: "conn-2", isActive: true });
    assert.equal(extracted, 0, "another connection is not reloaded");
    await harness.update({ connectionId: "conn-1" });
    await harness.update({ isActive: false });
    await harness.update({ isActive: true });
  }
  assert.deepEqual(failures, [["dist.zip", "disk full"], ["dist.zip", "sftp.extractTo.overwriteTitle"]]);
  assert.equal(extracted, 1, "the tab is reloaded once, when it is shown again");
});
