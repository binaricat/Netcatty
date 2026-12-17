import test from "node:test";
import assert from "node:assert/strict";
import { EncryptionService } from "../EncryptionService.ts";
import { createSyncCancelledError } from "../adapters/adapterAbort.ts";
import { syncToProviderImpl } from "./providerSyncMethods.ts";
import { loadSyncBaseImpl, rollbackCancelledProviderBaseImpl, syncAllProvidersImpl } from "./syncAllStorageMethods.ts";
import type { CloudProvider, SyncedFile, SyncPayload } from "../../../domain/sync.ts";

function payload(hostId: string): SyncPayload {
  return {
    hosts: [{
      id: hostId,
      label: hostId,
      hostname: hostId + ".example.com",
      port: 22,
      username: "root",
      tags: [],
      os: "linux",
    }],
    keys: [],
    identities: [],
    proxyProfiles: [],
    snippets: [],
    customGroups: [],
    snippetPackages: [],
    portForwardingRules: [],
    groupConfigs: [],
    settings: undefined,
    syncedAt: 0,
  } as unknown as SyncPayload;
}

function remoteFile(provider: CloudProvider, version: number, updatedAt: number): SyncedFile {
  return {
    meta: {
      version,
      updatedAt,
      deviceId: provider + "-device",
      deviceName: provider,
      appVersion: "0.0.0",
      iv: "",
      salt: "",
      algorithm: "AES-256-GCM",
      kdf: "PBKDF2",
      kdfIterations: 1,
    },
    payload: provider,
  } as unknown as SyncedFile;
}

test("syncToProviderImpl restores the pre-merge base when cancelled inside the merge path", async () => {
  const originalDecrypt = EncryptionService.decryptPayload;
  const originalEncrypt = EncryptionService.encryptPayload;
  const remote = payload("remote-only");
  const preMergeBase = payload("base");
  EncryptionService.decryptPayload = async () => remote;
  EncryptionService.encryptPayload = async () => remoteFile("github", 4, 400);
  const controller = new AbortController();
  let storedBase: SyncPayload | null = preMergeBase;
  const savedBases: SyncPayload[] = [];
  const clearedAnchors: string[] = [];
  try {
    const subject = {
      masterPassword: "pw",
      adapters: new Map(),
      providerDecryptSeq: { github: 0 },
      activeSyncAbortSignal: controller.signal,
      state: {
        securityState: "UNLOCKED",
        providers: { github: { provider: "github", status: "connected" } },
        syncStrategy: "smartMerge",
        syncState: "IDLE",
        lastError: null,
        localVersion: 3,
        deviceId: "local",
        deviceName: "Local",
        currentConflict: null,
      },
      getConnectedAdapter: async () => ({}),
      checkProviderConflict: async () => ({ conflict: true, remoteFile: remoteFile("github", 3, 300) }),
      loadSyncBase: async () => storedBase,
      saveSyncBase: async (incoming: SyncPayload) => {
        storedBase = incoming;
        savedBases.push(incoming);
      },
      clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
      removeFromStorage: () => {},
      loadProviderConnection: () => undefined,
      syncBaseKey: (provider: string) => "base:" + provider,
      convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
      updateProviderStatus: () => {},
      notifyStateChange: () => {},
      emit: () => {},
      exitBlockedState: () => {},
      // Simulate uploadToProvider persisting the merged base and then Stop
      // landing before the sync returns to Settings.
      uploadToProvider: async (_provider: CloudProvider, _adapter: unknown, _file: SyncedFile, payloadForBase: SyncPayload) => {
        storedBase = payloadForBase;
        savedBases.push(payloadForBase);
        controller.abort(createSyncCancelledError());
        return { success: true, provider: "github", action: "upload" };
      },
    };
    const result = await syncToProviderImpl.call(subject as never, "github", payload("local"));
    assert.equal(result.cancelled, true);
    assert.equal(storedBase, preMergeBase, "the pre-merge base must be restored");
    assert.ok(savedBases.includes(preMergeBase), "the pre-merge base must be restored");
    assert.deepEqual(clearedAnchors, ["github"]);
  } finally {
    EncryptionService.decryptPayload = originalDecrypt;
    EncryptionService.encryptPayload = originalEncrypt;
  }
});

test("syncAllProvidersImpl rolls back preferCloud peer fan-out base and anchor when cancelled", async () => {
  const originalDecrypt = EncryptionService.decryptPayload;
  const originalEncrypt = EncryptionService.encryptPayload;
  const cloudPayload = payload("cloud-only");
  const preUploadS3Base = payload("s3-base");
  EncryptionService.decryptPayload = async () => cloudPayload;
  EncryptionService.encryptPayload = async () => remoteFile("s3", 5, 500);
  const controller = new AbortController();
  const storedBases: Record<string, SyncPayload | null> = {
    github: payload("gh-base"),
    s3: preUploadS3Base,
  };
  const clearedAnchors: string[] = [];
  try {
    const subject = {
      masterPassword: "pw",
      adapters: new Map(),
      providerDecryptSeq: { github: 0, s3: 0 },
      activeSyncAbortSignal: controller.signal,
      state: {
        securityState: "UNLOCKED",
        providers: {
          github: { provider: "github", status: "connected", resourceId: "gist-1" },
          s3: { provider: "s3", status: "connected", resourceId: "bucket/key" },
        },
        syncStrategy: "preferCloud",
        syncState: "IDLE",
        lastError: null,
        localVersion: 3,
        deviceId: "local",
        deviceName: "Local",
        currentConflict: null,
      },
      getConnectedAdapter: async (provider: CloudProvider) => ({
        resourceId: provider === "github" ? "gist-1" : "bucket/key",
      }),
      checkProviderConflict: async (provider: CloudProvider) => {
        if (provider === "github") {
          return { conflict: true, remoteFile: remoteFile("github", 4, 400) };
        }
        return { conflict: false, remoteFile: remoteFile("s3", 3, 300) };
      },
      loadSyncBase: async (provider: CloudProvider) => storedBases[provider] ?? null,
      saveSyncBase: async (incoming: SyncPayload, provider: CloudProvider) => {
        storedBases[provider] = incoming;
      },
      clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
      removeFromStorage: () => {},
      loadProviderConnection: () => undefined,
      syncBaseKey: (provider: string) => "base:" + provider,
      convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
      updateProviderStatus: () => {},
      notifyStateChange: () => {},
      emit: () => {},
      exitBlockedState: () => {},
      // Simulate peer fan-out persisting the downloaded cloud payload as S3's
      // new base right before Stop cancels the sync (suppressing local apply).
      uploadToProvider: async (provider: CloudProvider, _adapter: unknown, _file: SyncedFile, payloadForBase: SyncPayload) => {
        storedBases[provider] = payloadForBase;
        controller.abort(createSyncCancelledError());
        return { success: true, provider, action: "upload" };
      },
    };
    const results = await syncAllProvidersImpl.call(subject as never, payload("local"));
    assert.equal(results.get("github")?.cancelled, true);
    assert.equal(results.get("s3")?.cancelled, true);
    assert.equal(storedBases.s3, preUploadS3Base, "peer pre-upload base must be restored");
    assert.deepEqual(clearedAnchors, ["s3"]);
  } finally {
    EncryptionService.decryptPayload = originalDecrypt;
    EncryptionService.encryptPayload = originalEncrypt;
  }
});

test("syncToProviderImpl fails closed when cancellation rollback ownership read fails and recovers before next sync", async () => {
  const originalDecrypt = EncryptionService.decryptPayload;
  const originalEncrypt = EncryptionService.encryptPayload;
  const remote = payload("remote-only");
  const preMergeBase = payload("base");
  EncryptionService.decryptPayload = async () => remote;
  EncryptionService.encryptPayload = async () => remoteFile("github", 4, 400);
  const controller = new AbortController();
  let storedBase: SyncPayload | null = preMergeBase;
  let storageReadable = true;
  let conflictChecks = 0;
  const clearedAnchors: string[] = [];
  const kvStore = new Map<string, unknown>();
  try {
    const subject = {
      masterPassword: "pw",
      adapters: new Map(),
      providerDecryptSeq: { github: 0 },
      activeSyncAbortSignal: controller.signal,
      state: {
        securityState: "UNLOCKED",
        providers: { github: { provider: "github", status: "connected" } },
        syncStrategy: "smartMerge",
        syncState: "IDLE",
        lastError: null as string | null,
        localVersion: 3,
        deviceId: "local",
        deviceName: "Local",
        currentConflict: null,
      },
      getConnectedAdapter: async () => ({}),
      checkProviderConflict: async () => {
        conflictChecks += 1;
        return { conflict: true, remoteFile: remoteFile("github", 3, 300) };
      },
      loadSyncBase: async () => {
        if (!storageReadable) throw new Error("IndexedDB unavailable");
        return storedBase;
      },
      saveSyncBase: async (incoming: SyncPayload) => {
        if (!storageReadable) throw new Error("IndexedDB unavailable");
        storedBase = incoming;
      },
      saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
      loadFromStorage: (key: string) => kvStore.get(key) ?? null,
      removeFromStorage: (key: string) => { kvStore.delete(key); },
      clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
      loadProviderConnection: () => undefined,
      syncBaseKey: (provider: string) => "base:" + provider,
      convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
      updateProviderStatus: (provider: CloudProvider, status: string, error?: string) => {
        subject.state.providers[provider] = { ...subject.state.providers[provider], status, error } as never;
      },
      notifyStateChange: () => {},
      emit: () => {},
      exitBlockedState: () => {},
      addSyncHistoryEntry: () => {},
      uploadToProvider: async (_provider: CloudProvider, _adapter: unknown, _file: SyncedFile, payloadForBase: SyncPayload) => {
        storedBase = payloadForBase;
        // Simulate IDB becoming unreadable right as Stop cancels the run.
        storageReadable = false;
        controller.abort(createSyncCancelledError());
        return { success: true, provider: "github", action: "upload" };
      },
    };

    // Run 1: Stop lands while IDB ownership read fails -> must fail closed.
    const first = await syncToProviderImpl.call(subject as never, "github", payload("local"));
    assert.equal(first.cancelled, true);
    assert.match(first.error ?? "", /rollback failed/i);
    assert.equal(subject.state.syncState, "ERROR");

    // Run 2: Retry while IDB is still unavailable -> blocked before conflict check.
    subject.activeSyncAbortSignal = new AbortController().signal;
    const blocked = await syncToProviderImpl.call(subject as never, "github", payload("local"));
    assert.equal(blocked.success, false);
    assert.match(blocked.error ?? "", /rollback failed/i);
    assert.equal(conflictChecks, 1, "must not inspect or merge while pending rollback cannot recover");

    // Run 3: IDB recovers -> pending rollback restores preMergeBase and clears anchor before sync proceeds.
    storageReadable = true;
    subject.uploadToProvider = async () => ({ success: true, provider: "github", action: "upload" });
    let baseSeenByMerge: SyncPayload | null = null;
    const origLoad = subject.loadSyncBase;
    subject.loadSyncBase = async () => {
      const value = await origLoad();
      baseSeenByMerge = value;
      return value;
    };
    const recovered = await syncToProviderImpl.call(subject as never, "github", payload("local"));
    assert.equal(recovered.success, true);
    assert.equal(baseSeenByMerge, preMergeBase, "recovered sync must merge against restored preMergeBase");
    assert.deepEqual(clearedAnchors, ["github"]);
  } finally {
    EncryptionService.decryptPayload = originalDecrypt;
    EncryptionService.encryptPayload = originalEncrypt;
  }
});

test("rollbackCancelledProviderBaseImpl fails closed when vault locks with wrapped loadSyncBase", async () => {
  const preMergeBase = payload("base");
  const writtenBase = payload("merged");
  const kvStore = new Map<string, unknown>();
  const subject = {
    state: {
      securityState: "LOCKED",
      unlockedKey: null as { derivedKey: CryptoKey } | null,
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    // Production CloudSyncManager wraps loadSyncBaseImpl in a prototype method.
    loadSyncBase(provider?: CloudProvider) {
      return loadSyncBaseImpl.call(this, provider);
    },
    syncBaseKey: (provider?: CloudProvider) => `base:${provider ?? ""}`,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => { kvStore.delete(key); },
  };

  const outcome = await rollbackCancelledProviderBaseImpl.call(subject as never, {
    provider: "github",
    prevBase: preMergeBase,
    writtenBase,
    initialConnection: { provider: "github", status: "connected", resourceId: "gist-1" } as never,
    resourceId: "gist-1",
  });

  assert.equal(outcome.ok, false);
  assert.match(outcome.ok ? "" : outcome.error, /encryption key is unavailable/i);
  assert.ok(kvStore.has("netcatty.sync.pendingCancelRollback.github"), "pending recovery marker must be retained while locked");
});
