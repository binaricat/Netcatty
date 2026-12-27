import test from "node:test";
import assert from "node:assert/strict";

import type { SyncPayload } from "../../domain/sync.ts";
import { getSyncPayloadDataHash } from "./autoSyncPayloadHash.ts";

const vault = (): SyncPayload => ({
  hosts: [{
    id: "host-1",
    label: "prod",
    hostname: "example.com",
    port: 22,
    username: "root",
    tags: [],
    os: "linux",
  }],
  keys: [],
  identities: [],
  snippets: [],
  customGroups: [],
  syncedAt: 1,
});

const remoteChats = [{
  id: "chat-1",
  title: "Chat",
  agentId: "catty",
  scope: { type: "global" as const },
  createdAt: 1,
  updatedAt: 1,
  messages: [],
}];

test("AI-sync-disabled hashes ignore remote chats copied onto a merged payload", () => {
  const local = vault();
  const merged = { ...vault(), aiSessions: remoteChats };

  assert.equal(
    getSyncPayloadDataHash(local, { includeAiSessions: false }),
    getSyncPayloadDataHash(merged, { includeAiSessions: false }),
  );
  assert.notEqual(
    getSyncPayloadDataHash(local, { includeAiSessions: true }),
    getSyncPayloadDataHash(merged, { includeAiSessions: true }),
  );
});
