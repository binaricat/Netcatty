import assert from "node:assert/strict";
import test from "node:test";

import type { Host, ManagedSource } from "./models.ts";
import {
  reconcileManagedSourceIdsAfterSync,
  sanitizeHostsForSync,
  withHostsSanitizedForSync,
  type SyncPayload,
} from "./sync.ts";

const host = (overrides: Partial<Host> = {}): Host => ({
  id: "host-1",
  label: "prod",
  hostname: "prod.example.com",
  username: "root",
  tags: [],
  os: "linux",
  protocol: "ssh",
  ...overrides,
});

const source = (id: string): ManagedSource => ({
  id,
  type: "ssh_config",
  filePath: "/home/tester/.ssh/config",
  groupName: "config - Managed",
  lastSyncedAt: 0,
});

test("sanitizeHostsForSync strips device-local managedSourceId", () => {
  const sanitized = sanitizeHostsForSync([
    host({ managedSourceId: "source-from-other-device", lastConnectedAt: 42 }),
  ]);

  assert.equal(sanitized?.[0]?.managedSourceId, undefined);
  assert.equal(sanitized?.[0]?.lastConnectedAt, undefined);
  assert.equal(sanitized?.[0]?.hostname, "prod.example.com");
});

test("withHostsSanitizedForSync strips managedSourceId from payload hosts", () => {
  const payload: SyncPayload = {
    hosts: [host({ managedSourceId: "source-1" })],
    keys: [],
    snippets: [],
    customGroups: [],
    syncedAt: 1,
  };

  const sanitized = withHostsSanitizedForSync(payload);
  assert.equal(sanitized.hosts[0]?.managedSourceId, undefined);
});

test("reconcileManagedSourceIdsAfterSync strips incoming ids missing from local sources", () => {
  const reconciled = reconcileManagedSourceIdsAfterSync(
    [host({ managedSourceId: "legacy-cloud-source" })],
    [host({ managedSourceId: "legacy-cloud-source" })],
    [],
  );

  assert.equal(reconciled?.[0]?.managedSourceId, undefined);
});

test("reconcileManagedSourceIdsAfterSync keeps a valid incoming managedSourceId", () => {
  const reconciled = reconcileManagedSourceIdsAfterSync(
    [host({ managedSourceId: "source-1" })],
    [host({ managedSourceId: "source-1" })],
    [source("source-1")],
  );

  assert.equal(reconciled?.[0]?.managedSourceId, "source-1");
});

test("reconcileManagedSourceIdsAfterSync retains a valid local managedSourceId when incoming omits it", () => {
  const reconciled = reconcileManagedSourceIdsAfterSync(
    [host({ label: "prod-renamed" })],
    [host({ managedSourceId: "source-1" })],
    [source("source-1")],
  );

  assert.equal(reconciled?.[0]?.managedSourceId, "source-1");
  assert.equal(reconciled?.[0]?.label, "prod-renamed");
});

test("reconcileManagedSourceIdsAfterSync does not restore an orphaned local managedSourceId", () => {
  const reconciled = reconcileManagedSourceIdsAfterSync(
    [host()],
    [host({ managedSourceId: "orphaned-source" })],
    [],
  );

  assert.equal(reconciled?.[0]?.managedSourceId, undefined);
});
