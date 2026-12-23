import assert from "node:assert/strict";
import test from "node:test";
import type { SftpExtractResult } from "../../../domain/sftpArchive";
import type { SftpPane } from "./types";
import { extractSftpArchiveForPane } from "./extractSftpArchive.ts";

function setup(isLocal = false) {
  let pane = { id: "pane-a", connection: { id: "conn-a", isLocal }, filenameEncoding: "gb18030" } as SftpPane;
  const calls: unknown[][] = [];
  const refreshes: string[] = [];
  const reply = { value: { success: true } as SftpExtractResult };
  const params = {
    getPane: () => pane,
    target: { paneId: "pane-a", connectionId: "conn-a" },
    request: { archivePath: "/srv/dist.zip", targetDir: "/srv/dist", overwrite: false },
    getSftpIdForConnection: (id: string) => id === "conn-a" ? "sftp-a" : undefined,
    bridge: {
      extractSftpArchive: async (...args: unknown[]) => { calls.push(["remote", ...args]); return reply.value; },
      extractLocalArchive: async (...args: unknown[]) => { calls.push(["local", ...args]); return reply.value; },
    },
    refresh: async (id: string) => { refreshes.push(id); },
    t: (key: string) => key,
  };
  return { params, calls, refreshes, reply, setPane: (value: SftpPane) => { pane = value; } };
}

test("extract-to uses the remote session or the local disk of the pane", async () => {
  const options = { targetDir: "/srv/dist", overwrite: false };
  const remote = setup();
  assert.deepEqual(await extractSftpArchiveForPane(remote.params), { success: true });
  assert.deepEqual(remote.calls, [["remote", "sftp-a", "/srv/dist.zip", "gb18030", options]]);
  assert.deepEqual(remote.refreshes, ["pane-a"]);
  const local = setup(true);
  await extractSftpArchiveForPane(local.params);
  assert.deepEqual(local.calls, [["local", "/srv/dist.zip", options]]);
});

test("a conflict changes nothing, and a changed connection is refused", async () => {
  const { params, calls, refreshes, reply, setPane } = setup();
  reply.value = { success: false, code: "EEXIST" };
  assert.equal((await extractSftpArchiveForPane(params)).code, "EEXIST");
  assert.deepEqual(refreshes, []);
  setPane({ id: "pane-a", connection: { id: "conn-b", isLocal: false } } as SftpPane);
  await assert.rejects(extractSftpArchiveForPane(params), /connectionChanged/);
  assert.equal(calls.length, 1);
});
