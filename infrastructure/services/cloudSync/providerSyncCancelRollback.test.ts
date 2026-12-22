import test from "node:test";
import assert from "node:assert/strict";
import { EncryptionService } from "../EncryptionService.ts";
import { createSyncCancelledError } from "../adapters/adapterAbort.ts";
import { syncToProviderImpl } from "./providerSyncMethods.ts";
import {
  loadSyncBaseImpl,
  reconcilePendingCancellationRollbackImpl,
  rollbackCancelledProviderBaseImpl,
  syncAllProvidersImpl,
} from "./syncAllStorageMethods.ts";
import { encryptedObjectStorageAsCloudAdapter } from "../adapters/encryptedObjectStorageBridge.ts";
import type { EncryptedObjectStorage } from "../../../domain/encryptedObjectStorage.ts";
import type { CloudProvider, SyncedFile, SyncPayload } from "../../../domain/sync.ts";
import { installFakeIndexedDb } from "../../../application/state/testSupport/fakeIndexedDb.ts";
import { idbGetSyncBlob, idbPutSyncBlob, resetSyncBlobIdbForTests } from "./syncBlobIdbStorage.ts";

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

test("syncAllProvidersImpl propagates Stop instead of returning shrinkBlocked with uncancelled download", async () => {
  const originalDecrypt = EncryptionService.decryptPayload;
  const smallCloudPayload = payload("cloud-only");
  const largeS3Base = {
    ...payload("h1"),
    hosts: ["h1", "h2", "h3", "h4"].map((id) => payload(id).hosts[0]),
  } as unknown as SyncPayload;
  EncryptionService.decryptPayload = async () => smallCloudPayload;
  const controller = new AbortController();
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
      loadSyncBase: async (provider: CloudProvider) => {
        if (provider === "s3") {
          // Stop lands while peer shrink-guard loadSyncBase is in flight.
          controller.abort(createSyncCancelledError());
          return largeS3Base;
        }
        return largeS3Base;
      },
      loadProviderConnection: () => undefined,
      syncBaseKey: (provider: string) => "base:" + provider,
      convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
      updateProviderStatus: () => {},
      notifyStateChange: () => {},
      emit: () => {},
      exitBlockedState: () => {},
    };

    const results = await syncAllProvidersImpl.call(subject as never, largeS3Base);
    assert.equal(results.get("github")?.cancelled, true);
    assert.equal(results.get("github")?.action, "none");
    assert.equal(results.get("s3")?.cancelled, true);
    assert.equal(results.get("s3")?.shrinkBlocked, undefined);
    assert.equal(subject.state.syncState, "IDLE");
  } finally {
    EncryptionService.decryptPayload = originalDecrypt;
  }
});

test("encryptedObjectStorageAsCloudAdapter forwards abort to connect/getCapabilities and ignores late signOut completions", async () => {
  let connectSignal: AbortSignal | undefined;
  let capabilitiesSignal: AbortSignal | undefined;
  let resolveCapabilities!: (caps: { revisions: boolean; conditionalWrites: boolean; atomicReplacement: boolean }) => void;

  const storage: EncryptedObjectStorage = {
    providerId: "plugin:test",
    async connect(_cfg, opts) {
      connectSignal = opts?.signal;
      return { account: { id: "acct-1", name: "User" } };
    },
    async disconnect() {},
    async getAccount() { return null; },
    async getCapabilities(opts) {
      capabilitiesSignal = opts?.signal;
      return new Promise((resolve) => {
        resolveCapabilities = resolve;
      });
    },
    async readObject() {
      return { found: false, key: "netcatty-vault.json", bytes: null };
    },
    async writeObject() {
      return { created: true };
    },
    async deleteObject() {
      return { deleted: true };
    },
  };

  const adapter = encryptedObjectStorageAsCloudAdapter(storage);
  const controller = new AbortController();
  const downloadPromise = adapter.download({ signal: controller.signal });

  // Wait a microtask so connect() finishes and getCapabilities() is pending.
  await Promise.resolve();
  await Promise.resolve();
  assert.ok(connectSignal, "storage.connect must receive an AbortSignal");
  assert.ok(capabilitiesSignal, "storage.getCapabilities must receive an AbortSignal");

  controller.abort(createSyncCancelledError());
  await assert.rejects(() => downloadPromise, /cancelled/i);
  assert.equal(capabilitiesSignal.aborted, true, "getCapabilities signal must be aborted on cancel");

  adapter.signOut();
  // Simulate late completion after cancel + signOut.
  resolveCapabilities({ revisions: true, conditionalWrites: true, atomicReplacement: true });
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(adapter.isAuthenticated, false, "late getCapabilities completion must not re-authenticate signed-out adapter");
  assert.equal(adapter.accountInfo, null, "late getCapabilities completion must not restore accountInfo");
});

for (const stop of [false, true]) {
  test(`syncAllProvidersImpl handles failed pre-upload snapshot read (stop=${stop})`, async () => {
    const controller = new AbortController();
    const originalDecrypt = EncryptionService.decryptPayload;
    const originalEncrypt = EncryptionService.encryptPayload;
    const remote = payload("remote-only");
    const existingBase = payload("existing-base");
    EncryptionService.decryptPayload = async () => remote;
    EncryptionService.encryptPayload = async () => remoteFile("github", 4, 400);
    let loadCount = 0;
    let uploadCalls = 0;
    try {
      const subject = {
        masterPassword: "pw",
        adapters: new Map(),
        providerDecryptSeq: { github: 0 },
        activeSyncAbortSignal: controller.signal,
        state: {
          securityState: "UNLOCKED",
          providers: {
            github: { provider: "github", status: "connected", resourceId: "gist-1" },
          },
          syncStrategy: "smartMerge",
          syncState: "IDLE",
          lastError: null as string | null,
          localVersion: 3,
          deviceId: "local",
          deviceName: "Local",
          currentConflict: null,
        },
        getConnectedAdapter: async () => ({ resourceId: "gist-1" }),
        checkProviderConflict: async () => ({ conflict: true, remoteFile: remoteFile("github", 3, 300) }),
        loadSyncBase: async () => {
          loadCount += 1;
          // Succeed during three-way merge & shrink-guard, then fail transiently on pre-upload snapshot.
          if (loadCount >= 3) {
            if (stop) controller.abort();
            throw new Error("Transient IndexedDB snapshot read failure");
          }
          return existingBase;
        },
        loadProviderConnection: () => undefined,
        syncBaseKey: (provider: string) => "base:" + provider,
        convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
        updateProviderStatus: () => {},
        notifyStateChange: () => {},
        emit: () => {},
        exitBlockedState: () => {},
        uploadToProvider: async () => {
          uploadCalls += 1;
          return { success: true, provider: "github", action: "upload" };
        },
      };

      const results = await syncAllProvidersImpl.call(subject as never, payload("local"));
      assert.equal(uploadCalls, 0, "must not start uploads when pre-upload rollback snapshot fails");
      if (stop) {
        assert.equal(results.get("github")?.cancelled, true);
        assert.equal(subject.state.syncState, "IDLE");
        assert.equal(subject.state.lastError, null);
        return;
      }
      assert.equal(subject.state.syncState, "ERROR");
      assert.equal(results.get("github")?.success, false);
      assert.match(results.get("github")?.error ?? "", /baseline snapshot/i);
    } finally {
      EncryptionService.decryptPayload = originalDecrypt;
      EncryptionService.encryptPayload = originalEncrypt;
    }
  });
}

test("reconcilePendingCancellationRollbackImpl restores pre-merge baseline from snapshot history after restart", async () => {
  const preMergeBase = { ...payload("ancestral-base"), syncedAt: 100 };
  const writtenBase = { ...payload("unapplied-merged"), syncedAt: 200 };
  let storedBase: SyncPayload | null = writtenBase;
  const clearedAnchors: string[] = [];
  const kvStore = new Map<string, unknown>([
    ["netcatty.sync.pendingCancelRollback.github", {
      writtenSyncedAt: 200,
      hasPrevBase: true,
      prevSyncedAt: 100,
    }],
  ]);

  const restartedManager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveSyncBase: async (incoming: SyncPayload) => { storedBase = incoming; },
    loadSyncSnapshots: async () => [{ id: "snap-1", timestamp: 150, payload: preMergeBase }],
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(storedBase, preMergeBase, "must restore ancestral pre-merge baseline from snapshot history");
  assert.deepEqual(clearedAnchors, ["github"]);
  assert.equal(kvStore.has("netcatty.sync.pendingCancelRollback.github"), false);
});

test("rollbackCancelledProviderBaseImpl keeps recovery pending when restoring an existing ancestor fails", async () => {
  const preMergeBase = { ...payload("ancestral-base"), syncedAt: 100 };
  const writtenBase = { ...payload("unapplied-merged"), syncedAt: 200 };
  let storedBase: SyncPayload | null = writtenBase;
  const kvStore = new Map<string, unknown>();
  const subject = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveSyncBase: async () => {
      throw new Error("Transient IndexedDB write failure");
    },
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    clearSyncAnchor: () => {},
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  const outcome = await rollbackCancelledProviderBaseImpl.call(subject as never, {
    provider: "github",
    prevBase: preMergeBase,
    writtenBase,
    initialConnection: { provider: "github", status: "connected", resourceId: "gist-1" } as never,
    resourceId: "gist-1",
  });

  assert.equal(outcome.ok, false, "must keep recovery pending instead of deleting ancestor");
  assert.equal(storedBase, writtenBase, "baseline must not be deleted when an ancestor existed");
  assert.ok(kvStore.has("netcatty.sync.pendingCancelRollback.github"));
});

test("reconcilePendingCancellationRollbackImpl preserves peer baseline committed while loading snapshots", async () => {
  const preMergeBase = { ...payload("ancestral-base"), syncedAt: 100 };
  const writtenBase = { ...payload("unapplied-merged"), syncedAt: 200 };
  const peerNewerBase = { ...payload("peer-newer"), syncedAt: 300 };
  let storedBase: SyncPayload | null = writtenBase;
  const clearedAnchors: string[] = [];
  const kvStore = new Map<string, unknown>([
    ["netcatty.sync.pendingCancelRollback.github", {
      writtenSyncedAt: 200,
      hasPrevBase: true,
      prevSyncedAt: 100,
    }],
  ]);

  const restartedManager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveSyncBase: async (incoming: SyncPayload) => { storedBase = incoming; },
    loadSyncSnapshots: async () => {
      // Simulate another window committing a newer baseline while snapshots load.
      storedBase = peerNewerBase;
      return [{ id: "snap-1", timestamp: 150, payload: preMergeBase }];
    },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(storedBase, peerNewerBase, "peer window's newer baseline must be preserved untouched");
  assert.deepEqual(clearedAnchors, [], "peer window's newer anchor must not be cleared");
  assert.equal(kvStore.has("netcatty.sync.pendingCancelRollback.github"), false);
});

test("reconcilePendingCancellationRollbackImpl reconciles newer localStorage marker even when IndexedDB holds an older marker", async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const markerKey = "netcatty.sync.pendingCancelRollback.github";
  // Simulate an older marker left in IndexedDB (200) while a newer marker (300)
  // was persisted in localStorage alongside the unapplied baseline (300).
  await idbPutSyncBlob(markerKey, JSON.stringify({
    writtenSyncedAt: 200,
    hasPrevBase: false,
    prevSyncedAt: null,
  }));

  const unappliedBase = { ...payload("unapplied-300"), syncedAt: 300 };
  let storedBase: SyncPayload | null = unappliedBase;
  const clearedAnchors: string[] = [];
  const kvStore = new Map<string, unknown>([
    [markerKey, {
      writtenSyncedAt: 300,
      hasPrevBase: false,
      prevSyncedAt: null,
    }],
    ["base:github", "encoded-base-300"],
  ]);

  const restartedManager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => {
      kvStore.delete(key);
      if (key === "base:github") {
        storedBase = null;
      }
    },
    clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(storedBase, null, "must reconcile and clear the unapplied 300 baseline");
  assert.deepEqual(clearedAnchors, ["github"]);
  assert.equal(kvStore.has(markerKey), false, "newer localStorage marker must be cleared after recovery");
  assert.equal(await idbGetSyncBlob(markerKey), null, "stale IndexedDB marker must also be cleared");
});

test("rollbackCancelledProviderBaseImpl preserves lower-timestamp cancellation marker alongside older higher-timestamp marker", async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const markerKey = "netcatty.sync.pendingCancelRollback.github";
  // Existing older marker with higher payload syncedAt (300)
  await idbPutSyncBlob(markerKey, JSON.stringify({
    writtenSyncedAt: 300,
    hasPrevBase: false,
    prevSyncedAt: null,
  }));

  const lowerTsBase = { ...payload("remote-200"), syncedAt: 200 };
  let storedBase: SyncPayload | null = lowerTsBase;
  const kvStore = new Map<string, unknown>([
    [markerKey, { writtenSyncedAt: 300, hasPrevBase: false, prevSyncedAt: null }],
    ["base:github", "encoded-base-200"],
  ]);

  // Simulate rollback failure on the newer cancellation that wrote baseline 200
  const failingManager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveSyncBase: async () => { throw new Error("IDB busy"); },
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => {
      if (key === "base:github") {
        throw new Error("Simulated rollback clear failure");
      }
      kvStore.delete(key);
    },
    clearSyncAnchor: () => {},
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  const outcome = await rollbackCancelledProviderBaseImpl.call(failingManager as never, {
    provider: "github",
    prevBase: null,
    writtenBase: lowerTsBase,
    initialConnection: { provider: "github", status: "connected", resourceId: "gist-1" } as never,
    resourceId: "gist-1",
  });
  assert.equal(outcome.ok, false);

  // After restart, recovery must reconcile baseline 200 and prune stale 300
  const clearedAnchors: string[] = [];
  const restartedManager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    removeFromStorage: (key: string) => {
      kvStore.delete(key);
      if (key === "base:github") storedBase = null;
    },
    clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(storedBase, null, "must reconcile lower-timestamp baseline 200 rather than letting 300 shadow it");
  assert.deepEqual(clearedAnchors, ["github"]);
  assert.equal(kvStore.has(markerKey), false);
  assert.equal(await idbGetSyncBlob(markerKey), null);
});

test("reconcilePendingCancellationRollbackImpl re-reads and reconciles a new marker recorded during snapshot load conflict", async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const markerKey = "netcatty.sync.pendingCancelRollback.github";
  const preMergeBase = { ...payload("ancestral-100"), syncedAt: 100 };
  const initialCancelled = { ...payload("cancelled-200"), syncedAt: 200 };
  const peerNewCancelled = { ...payload("peer-cancelled-300"), syncedAt: 300 };
  let storedBase: SyncPayload | null = initialCancelled;
  const clearedAnchors: string[] = [];
  const kvStore = new Map<string, unknown>([
    [markerKey, { writtenSyncedAt: 200, hasPrevBase: true, prevSyncedAt: 100 }],
    ["base:github", "encoded-base-200"],
  ]);

  const restartedManager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveSyncBase: async (incoming: SyncPayload) => { storedBase = incoming; },
    loadSyncSnapshots: async () => {
      // Simulate a peer window recovering 200, writing a new cancelled baseline
      // 300, and recording marker 300 while we awaited loadSyncSnapshots().
      storedBase = peerNewCancelled;
      kvStore.set("base:github", "encoded-base-300");
      kvStore.set(markerKey, {
        markers: [
          { writtenSyncedAt: 200, hasPrevBase: true, prevSyncedAt: 100 },
          { writtenSyncedAt: 300, hasPrevBase: false, prevSyncedAt: null },
        ],
      });
      return [{ id: "snap-1", timestamp: 150, payload: preMergeBase }];
    },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => {
      kvStore.delete(key);
      if (key === "base:github") storedBase = null;
    },
    clearSyncAnchor: (provider: string) => { clearedAnchors.push(provider); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(storedBase, null, "must re-read and reconcile peer window's newly recorded marker 300");
  assert.deepEqual(clearedAnchors, ["github"]);
  assert.equal(kvStore.has(markerKey), false);
});

test("uploadToProviderImpl preserves cancellation when Stop aborts conditional-write conflict recovery download", async () => {
  const { uploadToProviderImpl } = await import("./providerSyncMethods.ts");
  const controller = new AbortController();
  const emittedEvents: Array<{ type: string }> = [];
  const historyEntries: unknown[] = [];
  let downloadCalled = false;

  const adapter = {
    upload: async () => {
      const conflictError = new Error("Conditional write failed (412 Precondition Failed)");
      (conflictError as Error & { code?: string }).code = "conditional_write_conflict";
      throw conflictError;
    },
    download: async ({ signal }: { signal?: AbortSignal } = {}) => {
      downloadCalled = true;
      controller.abort();
      assert.equal(signal?.aborted, true);
      throw createSyncCancelledError();
    },
  };
  const subject = {
    masterPassword: "pw",
    activeSyncAbortSignal: controller.signal,
    state: {
      securityState: "UNLOCKED",
      providers: { webdav: { provider: "webdav", status: "syncing" } },
      syncState: "SYNCING",
      lastError: null,
      localVersion: 1,
      localUpdatedAt: 100,
      deviceId: "local",
      deviceName: "Local",
      currentConflict: null,
    },
    updateProviderStatus: (_provider: string, status: string) => {
      (subject.state.providers.webdav as { status: string }).status = status;
    },
    emit: (event: { type: string }) => {
      emittedEvents.push(event);
    },
    addSyncHistoryEntry: (entry: unknown) => {
      historyEntries.push(entry);
    },
  };

  const result = await uploadToProviderImpl.call(
    subject as never,
    "webdav",
    adapter as never,
    remoteFile("webdav", 2, 200),
    payload("local"),
  );
  assert.equal(downloadCalled, true);
  assert.deepEqual(result, {
    success: false,
    provider: "webdav",
    action: "none",
    cancelled: true,
  });
  assert.equal(emittedEvents.some((e) => e.type === "SYNC_ERROR"), false);
  assert.equal(emittedEvents.some((e) => e.type === "CONFLICT_DETECTED"), false);
  assert.equal(subject.state.providers.webdav.status, "connected");
  assert.equal(subject.state.lastError, null);
  assert.equal(historyEntries.length, 0);
});

test("rollbackCancelledProviderBaseImpl keeps recovery pending when clearSyncAnchor fails after restoring prevBase", async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const prevBase = { ...payload("ancestral"), syncedAt: 100 };
  const writtenBase = { ...payload("cancelled-merged"), syncedAt: 200 };
  let storedBase: SyncPayload | null = writtenBase;
  let anchorCleared = false;
  let failAnchor = true;
  let saveCalls = 0;
  const kvStore = new Map<string, unknown>();

  const manager = {
    state: {
      securityState: "UNLOCKED",
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    loadSyncBase: async () => storedBase,
    saveSyncBase: async (incoming: SyncPayload) => {
      saveCalls += 1;
      storedBase = incoming;
    },
    clearSyncAnchor: () => {
      if (failAnchor) {
        throw new Error("localStorage.removeItem failed");
      }
      anchorCleared = true;
    },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: () => {
      // Simulate localStorage also failing alongside clearSyncAnchor so
      // durable marker recovery must survive via IndexedDB.
      throw new Error("localStorage.setItem failed");
    },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  const firstOutcome = await rollbackCancelledProviderBaseImpl.call(manager as never, {
    provider: "github",
    prevBase,
    writtenBase,
    initialConnection: manager.state.providers.github as never,
    resourceId: "gist-1",
  });

  assert.equal(firstOutcome.ok, false, "must fail closed instead of mistaking restored prevBase for peer replacement");
  assert.deepEqual(storedBase, prevBase);
  assert.equal(anchorCleared, false);
  assert.equal(saveCalls, 1);

  // Retry while clearSyncAnchor still fails must remain blocked without rewriting prevBase.
  await assert.rejects(
    () => reconcilePendingCancellationRollbackImpl.call(manager as never, "github"),
    /unable to invalidate sync anchor/i,
  );
  assert.equal(saveCalls, 1);
  assert.equal(anchorCleared, false);

  // Simulate app restart (in-memory pendingCancellationRollbacks cleared, IDB marker intact).
  const restartedManager = {
    ...manager,
    pendingCancellationRollbacks: new Map(),
  };
  await assert.rejects(
    () => reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github"),
    /localStorage\.removeItem failed/,
  );
  assert.equal(anchorCleared, false);

  // Once anchor invalidation succeeds, recovery clears the anchor and unblocks sync.
  failAnchor = false;
  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(anchorCleared, true);
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

test("reconcilePendingCancellationRollbackImpl preserves anchorCleanupPending when post-CAS convergent IDB delete fails", async (t) => {
  const { encryptLocalStorageValue } = await import("./encryptedLocalStorage.ts");
  const { FakeObjectStore } = await import("../../../application/state/testSupport/fakeIndexedDb.ts");
  const fakeIdb = installFakeIndexedDb();
  const originalDelete = FakeObjectStore.prototype.delete;
  t.after(() => {
    FakeObjectStore.prototype.delete = originalDelete;
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const writtenBase = { ...payload("cancelled-no-ancestor"), syncedAt: 250 };
  const baseKey = "base:github";
  const convKey = "baseline:github";
  const markerKey = "netcatty.sync.pendingCancelRollback.github";

  const cancelledCiphertext = await encryptLocalStorageValue(writtenBase, derivedKey);
  await idbPutSyncBlob(baseKey, cancelledCiphertext);
  await idbPutSyncBlob(convKey, "stale-convergent-baseline");
  await idbPutSyncBlob(markerKey, JSON.stringify({
    markers: [{ writtenSyncedAt: 250, hasPrevBase: false, prevSyncedAt: null }],
  }));

  let failConvDeleteOnce = true;
  FakeObjectStore.prototype.delete = function (key: IDBValidKey) {
    if (String(key) === convKey && failConvDeleteOnce) {
      failConvDeleteOnce = false;
      throw new Error("transient idb delete failure");
    }
    return originalDelete.call(this, key);
  };

  let anchorCleared = false;
  const kvStore = new Map<string, unknown>();
  kvStore.set(baseKey, cancelledCiphertext);
  const restartedManager = {
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey },
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
    },
    clearSyncAnchor: () => { anchorCleared = true; },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await assert.rejects(
    () => reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github"),
    /transient idb delete failure/,
  );

  assert.equal(await idbGetSyncBlob(baseKey), null, "CAS already deleted the legacy baseline");
  assert.equal(await idbGetSyncBlob(convKey), "stale-convergent-baseline");
  assert.equal(anchorCleared, false);

  // Retry after baseKey is already gone must NOT prune the marker as stale:
  // it must finish deleting convKey and invalidating the sync anchor.
  // Model a process exit after IDB deletion but before legacy cleanup.
  kvStore.set(baseKey, cancelledCiphertext);
  await reconcilePendingCancellationRollbackImpl.call(restartedManager as never, "github");
  assert.equal(kvStore.has(baseKey), false);
  assert.equal(await idbGetSyncBlob(convKey), null);
  assert.equal(anchorCleared, true);
  assert.equal(await idbGetSyncBlob(markerKey), null);
});

for (const prevBase of [{ ...payload("ancestral-100"), syncedAt: 100 }, null]) {
  test(`rollbackCancelledProviderBaseImpl preserves peer baseline committed during decryption (${prevBase ? "restore" : "no-ancestor"})`, async (t) => {
    const { encryptLocalStorageValue } = await import("./encryptedLocalStorage.ts");
    const fakeIdb = installFakeIndexedDb();
    const originalDecrypt = globalThis.crypto.subtle.decrypt.bind(globalThis.crypto.subtle);
    t.after(() => {
      globalThis.crypto.subtle.decrypt = originalDecrypt;
      resetSyncBlobIdbForTests();
      fakeIdb.restore();
    });

    const derivedKey = await globalThis.crypto.subtle.generateKey(
      { name: "AES-GCM", length: 256 },
      true,
      ["encrypt", "decrypt"],
    );
    const writtenBase = { ...payload("cancelled-200"), syncedAt: 200 };
    const peerBase = { ...payload("peer-300"), syncedAt: 300 };
    const baseKey = "base:github";
    const peerCiphertext = await encryptLocalStorageValue(peerBase, derivedKey);

    await idbPutSyncBlob(baseKey, await encryptLocalStorageValue(writtenBase, derivedKey));

    let injectedPeerCommit = false;
    globalThis.crypto.subtle.decrypt = (async (...args: Parameters<typeof originalDecrypt>) => {
      const plaintext = await originalDecrypt(...args);
      if (!injectedPeerCommit) {
        injectedPeerCommit = true;
        // Simulate another window committing a newer baseline while live
        // rollback awaited decryption of the inspected record.
        await idbPutSyncBlob(baseKey, peerCiphertext);
      }
      return plaintext;
    }) as typeof globalThis.crypto.subtle.decrypt;

    let anchorCleared = false;
    const kvStore = new Map<string, unknown>();
    const manager = {
      state: {
        securityState: "UNLOCKED",
        unlockedKey: { derivedKey },
        providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
      },
      clearSyncAnchor: () => { anchorCleared = true; },
      loadFromStorage: (key: string) => kvStore.get(key) ?? null,
      saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
      removeFromStorage: (key: string) => { kvStore.delete(key); },
      syncBaseKey: (provider: string) => "base:" + provider,
      convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    };

    const outcome = await rollbackCancelledProviderBaseImpl.call(manager as never, {
      provider: "github",
      prevBase,
      writtenBase,
      initialConnection: manager.state.providers.github as never,
      resourceId: "gist-1",
    });

    assert.deepEqual(outcome, { ok: true });
    assert.equal(
      await idbGetSyncBlob(baseKey),
      peerCiphertext,
      "CAS-bound live rollback must not overwrite or delete a peer baseline committed during decryption",
    );
    assert.equal(anchorCleared, false);
  });
}

test("syncToProviderImpl fails before merge persistence when strict rollback snapshot read fails", async (t) => {
  const { encryptLocalStorageValue } = await import("./encryptedLocalStorage.ts");
  const { FakeObjectStore } = await import("../../../application/state/testSupport/fakeIndexedDb.ts");
  const fakeIdb = installFakeIndexedDb();
  const originalGet = FakeObjectStore.prototype.get;
  const originalDecryptPayload = EncryptionService.decryptPayload;
  t.after(() => {
    FakeObjectStore.prototype.get = originalGet;
    EncryptionService.decryptPayload = originalDecryptPayload;
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const ancestralBase = { ...payload("ancestral"), syncedAt: 100 };
  const baseKey = "base:github";
  const ancestralCiphertext = await encryptLocalStorageValue(ancestralBase, derivedKey);
  await idbPutSyncBlob(baseKey, ancestralCiphertext);

  EncryptionService.decryptPayload = async () => payload("remote-only");

  let failBaseReadOnce = true;
  FakeObjectStore.prototype.get = function (key: IDBValidKey) {
    if (String(key) === baseKey && failBaseReadOnce) {
      failBaseReadOnce = false;
      throw new Error("transient idb read failure");
    }
    return originalGet.call(this, key);
  };

  let saveBaseCalled = false;
  let uploadCalled = false;
  const kvStore = new Map<string, unknown>();
  const subject = {
    masterPassword: "pw",
    adapters: new Map(),
    providerDecryptSeq: { github: 0 },
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey },
      providers: { github: { provider: "github", status: "connected", resourceId: "gist-1" } },
      syncStrategy: "smartMerge",
      syncState: "IDLE",
      lastError: null,
      localVersion: 1,
      deviceId: "local",
      deviceName: "Local",
      currentConflict: null,
    },
    getConnectedAdapter: async () => ({
      upload: async () => {
        uploadCalled = true;
        return "gist-1";
      },
    }),
    checkProviderConflict: async () => ({ conflict: true, remoteFile: remoteFile("github", 2, 200) }),
    loadSyncBase: async () => {
      throw new Error("should not call lossy loadSyncBase");
    },
    saveSyncBase: async () => { saveBaseCalled = true; },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    updateProviderStatus: () => {},
    emit: () => {},
    notifyStateChange: () => {},
    addSyncHistoryEntry: () => {},
    exitBlockedState: () => {},
  };

  const result = await syncToProviderImpl.call(subject as never, "github", payload("local"));
  assert.equal(result.success, false);
  assert.match(result.error ?? "", /Unable to read local sync baseline snapshot before merge/i);
  assert.equal(saveBaseCalled, false);
  assert.equal(uploadCalled, false);
  assert.equal(await idbGetSyncBlob(baseKey), ancestralCiphertext);
});

test("reconcilePendingCancellationRollbackImpl preserves peer anchorCleanupPending when retiring a stale in-memory rollback with the same writtenSyncedAt", async (t) => {
  const { encryptLocalStorageValue } = await import("./encryptedLocalStorage.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const prevBase = { ...payload("ancestral-100"), syncedAt: 100 };
  const writtenBase = { ...payload("cancelled-200"), syncedAt: 200 };
  const baseKey = "base:github";
  const markerKey = "netcatty.sync.pendingCancelRollback.github";

  // Window B already restored prevBase to IDB, failed clearSyncAnchor, and
  // upgraded the persisted marker to anchorCleanupPending: true under the
  // same writtenSyncedAt = 200.
  await idbPutSyncBlob(baseKey, await encryptLocalStorageValue(prevBase, derivedKey));
  const upgradedMarker = {
    markers: [{ writtenSyncedAt: 200, hasPrevBase: true, prevSyncedAt: 100, anchorCleanupPending: true }],
  };
  await idbPutSyncBlob(markerKey, JSON.stringify(upgradedMarker));
  const sharedKv = new Map<string, unknown>([[markerKey, upgradedMarker]]);

  let failAnchor = true;
  let anchorCleared = false;
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };

  // Window A still retains the pre-upgrade in-memory pending rollback for 200.
  const windowA = {
    pendingCancellationRollbacks: new Map([
      ["github", { prevBase, writtenBase, initialConnection: connection, resourceId: "gist-1" }],
    ]),
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey },
      providers: { github: connection },
    },
    clearSyncAnchor: () => {
      if (failAnchor) {
        throw new Error("anchor removal still failing");
      }
      anchorCleared = true;
    },
    loadFromStorage: (key: string) => sharedKv.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { sharedKv.set(key, value); },
    removeFromStorage: (key: string) => { sharedKv.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  // Window A retires its stale in-memory entry (seeing prevBase instead of
  // writtenBase), MUST keep Window B's persisted anchorCleanupPending marker,
  // and MUST attempt clearSyncAnchor (blocking sync while it fails).
  await assert.rejects(
    () => reconcilePendingCancellationRollbackImpl.call(windowA as never, "github"),
    /anchor removal still failing/,
  );
  assert.equal(anchorCleared, false);
  assert.ok(await idbGetSyncBlob(markerKey), "IDB anchorCleanupPending marker must be preserved");
  assert.ok(sharedKv.has(markerKey), "localStorage anchorCleanupPending marker must be preserved");

  // Once anchor removal succeeds, reconciliation clears the anchor and marker.
  failAnchor = false;
  await reconcilePendingCancellationRollbackImpl.call(windowA as never, "github");
  assert.equal(anchorCleared, true);
  assert.equal(await idbGetSyncBlob(markerKey), null);
  assert.equal(sharedKv.has(markerKey), false);
});

test("rollbackCancelledProviderBaseImpl does not overwrite a peer window's valid re-commit of the same payload and syncedAt", async (t) => {
  const { loadSyncSnapshotsImpl, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const prevBase = { ...payload("ancestral-100"), syncedAt: 100 };
  const sameRevisionPayload = { ...payload("cloud-rev-200"), syncedAt: 200 };
  const baseKey = "base:github";
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const sharedKv = new Map<string, unknown>();

  const makeWindow = (unlocked: boolean) => ({
    state: {
      securityState: unlocked ? "UNLOCKED" : "LOCKED",
      unlockedKey: unlocked ? { derivedKey } : null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadSyncSnapshots(provider?: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
    loadFromStorage: (key: string) => sharedKv.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { sharedKv.set(key, value); },
    removeFromStorage: (key: string) => { sharedKv.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  });

  // 1. Seed ancestral baseline, then Window A writes sameRevisionPayload and
  //    defers rollback because its vault locks before ownership verification.
  const windowA = makeWindow(true);
  await saveSyncBaseImpl.call(windowA as never, prevBase, "github");
  await saveSyncBaseImpl.call(windowA as never, sameRevisionPayload, "github");
  windowA.state.securityState = "LOCKED";
  windowA.state.unlockedKey = null;
  const deferredOutcome = await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase,
    writtenBase: sameRevisionPayload,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.equal(deferredOutcome.ok, false);

  // 2. Window B recovers Window A's deferred rollback, then later applies and
  //    commits the exact same remote revision (new AES-GCM IV / ciphertext).
  const windowB = makeWindow(true);
  await reconcilePendingCancellationRollbackImpl.call(windowB as never, "github");
  const peerCommitPayload = { ...payload("cloud-rev-200"), syncedAt: 200 };
  await saveSyncBaseImpl.call(windowB as never, peerCommitPayload, "github");
  const peerCiphertext = await idbGetSyncBlob(baseKey);
  assert.ok(peerCiphertext);

  // 3. Window A unlocks and runs reconciliation: its stale in-memory rollback
  //    MUST see the write-tag mismatch and leave Window B's valid base intact.
  windowA.state.securityState = "UNLOCKED";
  windowA.state.unlockedKey = { derivedKey };
  await reconcilePendingCancellationRollbackImpl.call(windowA as never, "github");
  assert.equal(
    await idbGetSyncBlob(baseKey),
    peerCiphertext,
    "Window A must not overwrite Window B's valid re-commit of the same payload/syncedAt",
  );
});

test("rollbackCancelledProviderBaseImpl still reconciles after same-account OAuth re-auth updates display profile", async (t) => {
  const { saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const prevBase = { ...payload("ancestral-100"), syncedAt: 100 };
  const writtenBase = { ...payload("cancelled-200"), syncedAt: 200 };
  const initialConnection = {
    provider: "github",
    status: "connected",
    resourceId: "gist-1",
    account: { id: "gh-user-42", name: "Old Name", avatarUrl: "https://example.com/old.png" },
  };
  const refreshedConnection = {
    provider: "github",
    status: "connected",
    resourceId: "gist-1",
    account: { id: "gh-user-42", name: "New Name", avatarUrl: "https://example.com/new.png" },
  };
  const kvStore = new Map<string, unknown>();
  let anchorCleared = false;

  const manager = {
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey },
      providers: { github: initialConnection },
    },
    clearSyncAnchor: () => { anchorCleared = true; },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await saveSyncBaseImpl.call(manager as never, prevBase, "github");
  await saveSyncBaseImpl.call(manager as never, writtenBase, "github");

  // Simulate same-account OAuth re-auth refreshing name/avatar before rollback runs.
  manager.state.providers.github = refreshedConnection;
  const outcome = await rollbackCancelledProviderBaseImpl.call(manager as never, {
    provider: "github",
    prevBase,
    writtenBase,
    initialConnection: initialConnection as never,
    resourceId: "gist-1",
  });

  assert.deepEqual(outcome, { ok: true });
  assert.equal(anchorCleared, true);
  const restored = await loadSyncBaseImpl.call(manager as never, "github");
  assert.equal(restored?.syncedAt, 100);
  assert.deepEqual(restored?.hosts, prevBase.hosts);
});

test("reconcilePendingCancellationRollbackImpl preserves and reconciles Window B's rollback marker sharing syncedAt with Window A's retired stale rollback", async (t) => {
  const { loadSyncSnapshotsImpl, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const prevBase = { ...payload("ancestral-100"), syncedAt: 100 };
  const revisionA = { ...payload("cloud-rev-200"), syncedAt: 200 };
  const revisionB = { ...payload("cloud-rev-200"), syncedAt: 200 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const sharedKv = new Map<string, unknown>();
  let anchorClearedCount = 0;

  const makeWindow = (unlocked: boolean) => ({
    state: {
      securityState: unlocked ? "UNLOCKED" : "LOCKED",
      unlockedKey: unlocked ? { derivedKey } : null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => { anchorClearedCount += 1; },
    loadSyncSnapshots(provider?: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
    loadFromStorage: (key: string) => sharedKv.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { sharedKv.set(key, value); },
    removeFromStorage: (key: string) => { sharedKv.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  });

  // 1. Seed ancestral baseline; Window A writes revisionA (tag T_A) and defers rollback.
  const windowA = makeWindow(true);
  await saveSyncBaseImpl.call(windowA as never, prevBase, "github");
  await saveSyncBaseImpl.call(windowA as never, revisionA, "github");
  windowA.state.securityState = "LOCKED";
  windowA.state.unlockedKey = null;
  const deferredA = await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase,
    writtenBase: revisionA,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.equal(deferredA.ok, false);

  // 2. Window B recovers A's deferred rollback, then writes revisionB (same
  //    syncedAt=200, new tag T_B) and defers its own rollback on lock.
  const windowB = makeWindow(true);
  await reconcilePendingCancellationRollbackImpl.call(windowB as never, "github");
  await saveSyncBaseImpl.call(windowB as never, revisionB, "github");
  windowB.state.securityState = "LOCKED";
  windowB.state.unlockedKey = null;
  const deferredB = await rollbackCancelledProviderBaseImpl.call(windowB as never, {
    provider: "github",
    prevBase,
    writtenBase: revisionB,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.equal(deferredB.ok, false);
  const clearsBeforeWindowARetry = anchorClearedCount;

  // 3. Window A unlocks and reconciles: retiring its stale in-memory T_A entry
  //    must NOT delete Window B's T_B marker, so Window A immediately reconciles
  //    B's unapplied baseline back to prevBase and invalidates the anchor.
  windowA.state.securityState = "UNLOCKED";
  windowA.state.unlockedKey = { derivedKey };
  await reconcilePendingCancellationRollbackImpl.call(windowA as never, "github");
  const restored = await loadSyncBaseImpl.call(windowA as never, "github");
  assert.equal(restored?.syncedAt, 100, "Window B's unapplied baseline must be rolled back to prevBase");
  assert.deepEqual(restored?.hosts, prevBase.hosts);
  assert.equal(anchorClearedCount, clearsBeforeWindowARetry + 1);
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

test("rollbackCancelledProviderBaseImpl still reconciles after reconnecting plugin provider with reordered config keys", async (t) => {
  const { saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const prevBase = { ...payload("ancestral-100"), syncedAt: 100 };
  const writtenBase = { ...payload("cancelled-200"), syncedAt: 200 };
  const providerId = "plugin:demo:sync" as CloudProvider;
  const initialConnection = {
    provider: providerId,
    status: "connected",
    resourceId: "res-1",
    account: { id: "acct-1", name: "Old" },
    config: { endpoint: "https://sync.example", nested: { a: 1, b: 2 }, bucket: "vault" },
    credential: { kind: "secret", id: "cred-1", key: "token" },
  };
  const reconnectedConnection = {
    provider: providerId,
    status: "connected",
    resourceId: "res-1",
    account: { id: "acct-1", name: "Refreshed" },
    config: { bucket: "vault", nested: { b: 2, a: 1 }, endpoint: "https://sync.example", extra: undefined },
    credential: { key: "token", kind: "secret", id: "cred-1" },
  };
  const kvStore = new Map<string, unknown>();
  let anchorCleared = false;

  const manager = {
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey },
      providers: { [providerId]: initialConnection },
    },
    clearSyncAnchor: () => { anchorCleared = true; },
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  };

  await saveSyncBaseImpl.call(manager as never, prevBase, providerId);
  await saveSyncBaseImpl.call(manager as never, writtenBase, providerId);

  manager.state.providers[providerId] = reconnectedConnection;
  const outcome = await rollbackCancelledProviderBaseImpl.call(manager as never, {
    provider: providerId,
    prevBase,
    writtenBase,
    initialConnection: initialConnection as never,
    resourceId: "res-1",
  });

  assert.deepEqual(outcome, { ok: true });
  assert.equal(anchorCleared, true);
  const restored = await loadSyncBaseImpl.call(manager as never, providerId);
  assert.equal(restored?.syncedAt, 100);
  assert.deepEqual(restored?.hosts, prevBase.hosts);
});

test("rollbackCancelledProviderBaseImpl preserves ancestor recovery ownership when restoring an unapplied overlapping baseline", async (t) => {
  const { loadSyncSnapshotsImpl, readSyncBaseStrict, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const ancestor100 = { ...payload("ancestor-100"), syncedAt: 100 };
  const unappliedA200 = { ...payload("unapplied-a-200"), syncedAt: 200 };
  const unappliedB300 = { ...payload("unapplied-b-300"), syncedAt: 300 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const kvStore = new Map<string, unknown>();

  const makeWindow = () => ({
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey } as { derivedKey: CryptoKey } | null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    loadSyncSnapshots: function (provider: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
  });

  const windowA = makeWindow();
  const windowB = makeWindow();

  // 1. Seed valid ancestor 100, then Window A writes unapplied baseline 200.
  await saveSyncBaseImpl.call(windowA as never, ancestor100, "github");
  await saveSyncBaseImpl.call(windowA as never, unappliedA200, "github");

  // 2. Window B snapshots A's unapplied baseline 200 before A records deferred rollback.
  const prevBaseForB = await readSyncBaseStrict(windowB as never, "github");
  assert.equal(prevBaseForB?.syncedAt, 200);

  // 3. Window A locks and defers rollback for 200 (bound to 200's original write tag).
  windowA.state.securityState = "LOCKED";
  windowA.state.unlockedKey = null;
  const deferredA = await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase: ancestor100,
    writtenBase: unappliedA200,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.equal(deferredA.ok, false);

  // 4. Window B writes 300, then cancels and rolls back to prevBaseForB (200).
  await saveSyncBaseImpl.call(windowB as never, unappliedB300, "github");
  const rollbackB = await rollbackCancelledProviderBaseImpl.call(windowB as never, {
    provider: "github",
    prevBase: prevBaseForB,
    writtenBase: unappliedB300,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.deepEqual(rollbackB, { ok: true });

  // 5. Window A unlocks and reconciles: A's write tag must still match the restored
  //    200 ciphertext so A rolls back to ancestor100 instead of clearing its marker.
  windowA.state.securityState = "UNLOCKED";
  windowA.state.unlockedKey = { derivedKey };
  await reconcilePendingCancellationRollbackImpl.call(windowA as never, "github");

  const finalBase = await loadSyncBaseImpl.call(windowA as never, "github");
  assert.equal(finalBase?.syncedAt, 100, "ancestor 100 must be restored after overlapping rollback");
  assert.deepEqual(finalBase?.hosts, ancestor100.hosts);
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

test("reconcilePendingCancellationRollbackImpl keeps ownership when the earlier window cancels after restart recovery", async (t) => {
  const { loadSyncSnapshotsImpl, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const ancestor100 = { ...payload("ancestor-100"), syncedAt: 100 };
  const unappliedA200 = { ...payload("unapplied-a-200"), syncedAt: 200 };
  const unappliedB300 = { ...payload("unapplied-b-300"), syncedAt: 300 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const kvStore = new Map<string, unknown>();

  const makeWindow = () => ({
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey } as { derivedKey: CryptoKey } | null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    loadSyncSnapshots: function (provider: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
  });

  const windowA = makeWindow();
  const windowB = makeWindow();

  await saveSyncBaseImpl.call(windowA as never, ancestor100, "github");
  await saveSyncBaseImpl.call(windowA as never, unappliedA200, "github");
  await saveSyncBaseImpl.call(windowB as never, unappliedB300, "github");

  windowB.state.securityState = "LOCKED";
  windowB.state.unlockedKey = null;
  await rollbackCancelledProviderBaseImpl.call(windowB as never, {
    provider: "github",
    prevBase: unappliedA200,
    writtenBase: unappliedB300,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });

  const restarted = makeWindow();
  await reconcilePendingCancellationRollbackImpl.call(restarted as never, "github");
  assert.equal((await loadSyncBaseImpl.call(restarted as never, "github"))?.syncedAt, 200);

  const snapshots = await restarted.loadSyncSnapshots("github");
  assert.ok(snapshots.length > 0);
  assert.ok(snapshots.every(entry => entry.writeTag && !("encodedBase" in entry)));

  // A had no pending marker when B restored its predecessor.
  await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase: ancestor100,
    writtenBase: unappliedA200,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  const finalBase = await loadSyncBaseImpl.call(restarted as never, "github");
  assert.equal(finalBase?.syncedAt, 100);
  assert.deepEqual(finalBase?.hosts, ancestor100.hosts);
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

for (const scenario of ["earlier cancellation", "deferred rotation", "live rotation"] as const) {
  test(`legacy rollback retains write ownership across ${scenario}`, async (t) => {
    const { loadSyncSnapshotsImpl, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
    const fakeIdb = installFakeIndexedDb();
    t.after(() => {
      resetSyncBlobIdbForTests();
      fakeIdb.restore();
    });

    const derivedKey = await globalThis.crypto.subtle.generateKey(
      { name: "AES-GCM", length: 256 },
      true,
      ["encrypt", "decrypt"],
    );
    const ancestor100 = { ...payload("ancestor-100"), syncedAt: 100 };
    const unappliedA200 = { ...payload("unapplied-a-200"), syncedAt: 200 };
    const unappliedB300 = { ...payload("unapplied-b-300"), syncedAt: 300 };
    const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
    const kvStore = new Map<string, unknown>();

    const makeWindow = () => ({
      state: {
        securityState: "UNLOCKED",
        unlockedKey: { derivedKey } as { derivedKey: CryptoKey } | null,
        providers: { github: connection },
      },
      clearSyncAnchor: () => {},
      loadFromStorage: (key: string) => kvStore.get(key) ?? null,
      saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
      removeFromStorage: (key: string) => { kvStore.delete(key); },
      syncBaseKey: (provider: string) => "base:" + provider,
      syncSnapshotsKey: (provider: string) => "snaps:" + provider,
      convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
      loadSyncSnapshots: function (provider: CloudProvider) {
        return loadSyncSnapshotsImpl.call(this, provider);
      },
    });

    const windowA = makeWindow();
    const windowB = makeWindow();

    await saveSyncBaseImpl.call(windowA as never, ancestor100, "github");
    await saveSyncBaseImpl.call(windowA as never, unappliedA200, "github");
    const cancelA = () => rollbackCancelledProviderBaseImpl.call(windowA, {
      provider: "github", prevBase: ancestor100, writtenBase: unappliedA200,
      initialConnection: connection as never, resourceId: "gist-1",
    });
    const restarted = makeWindow();
    if (scenario === "earlier cancellation") {
      await saveSyncBaseImpl.call(windowB, unappliedB300, "github");
      assert.equal((await cancelA()).ok, true);
      // A third reader must not retire A's intent just because B is current.
      await reconcilePendingCancellationRollbackImpl.call(restarted, "github");
      assert.equal((await loadSyncBaseImpl.call(restarted, "github"))?.syncedAt, 300);
      assert.equal((await rollbackCancelledProviderBaseImpl.call(windowB, {
        provider: "github", prevBase: unappliedA200, writtenBase: unappliedB300,
        initialConnection: connection as never, resourceId: "gist-1",
      })).ok, true);
    } else {
      const { reencryptSyncStorageImpl } = await import("./convergentSyncStorageMethods.ts");
      const newKey = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, true, ["encrypt", "decrypt"]);
      if (scenario === "deferred rotation") {
        windowA.state.unlockedKey = null;
        assert.equal((await cancelA()).ok, false);
      }
      const { SYNC_STORAGE_KEYS } = await import("../../../domain/sync.ts");
      const config = { salt: "s1", kdf: "PBKDF2", kdfIterations: 1, createdAt: 1, verificationHash: "v1" } as const;
      kvStore.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, config);
      await reencryptSyncStorageImpl.call(windowB, derivedKey, newKey, { ...config, salt: "s2" });
      restarted.state.unlockedKey = { derivedKey: newKey };
      if (scenario === "live rotation") {
        windowA.state.unlockedKey = { derivedKey: newKey };
        assert.equal((await cancelA()).ok, true);
      }
    }
    await reconcilePendingCancellationRollbackImpl.call(restarted, "github");
    assert.deepEqual((await loadSyncBaseImpl.call(restarted, "github"))?.hosts, ancestor100.hosts);
    assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
  });
}

test("reconcilePendingCancellationRollbackImpl atomically rebinds ancestor marker during restart rollback and rolls back both unapplied baselines", async (t) => {
  const { loadSyncSnapshotsImpl, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const ancestor100 = { ...payload("ancestor-100"), syncedAt: 100 };
  const unappliedA200 = { ...payload("unapplied-a-200"), syncedAt: 200 };
  const unappliedB300 = { ...payload("unapplied-b-300"), syncedAt: 300 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const kvStore = new Map<string, unknown>();

  const makeWindow = () => ({
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey } as { derivedKey: CryptoKey } | null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    loadSyncSnapshots: function (provider: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
  });

  const windowA = makeWindow();
  const windowB = makeWindow();

  await saveSyncBaseImpl.call(windowA as never, ancestor100, "github");
  await saveSyncBaseImpl.call(windowA as never, unappliedA200, "github");
  await saveSyncBaseImpl.call(windowB as never, unappliedB300, "github");

  // Both windows lock and defer rollback before restart.
  windowA.state.securityState = "LOCKED";
  windowA.state.unlockedKey = null;
  await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase: ancestor100,
    writtenBase: unappliedA200,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });

  windowB.state.securityState = "LOCKED";
  windowB.state.unlockedKey = null;
  await rollbackCancelledProviderBaseImpl.call(windowB as never, {
    provider: "github",
    prevBase: unappliedA200,
    writtenBase: unappliedB300,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });

  // Fresh restarted window (no in-memory pending map) must atomically rebind
  // A's marker when restoring 200 from snapshot history, then roll 200 back to 100.
  const restarted = makeWindow();
  restarted.clearSyncAnchor = () => {
    const raw = fakeIdb.db.getOrCreateStore("blobs").records.get("netcatty.sync.pendingCancelRollback.github") as { value: string };
    assert.ok(JSON.parse(raw.value).markers.some((marker: { anchorCleanupPending?: boolean }) => marker.anchorCleanupPending === true),
      "anchor cleanup intent must already be durable when baseline restoration commits");
  };
  await reconcilePendingCancellationRollbackImpl.call(restarted as never, "github");

  const finalBase = await loadSyncBaseImpl.call(restarted as never, "github");
  assert.equal(finalBase?.syncedAt, 100, "restart recovery must unwind both B(300) and A(200) to ancestor 100");
  assert.deepEqual(finalBase?.hosts, ancestor100.hosts);
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

test("reconcilePendingCancellationRollbackImpl preserves distinct ancestor markers that share the same syncedAt", async (t) => {
  const { loadSyncSnapshotsImpl, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const ancestor100 = { ...payload("ancestor-100"), syncedAt: 100 };
  const unappliedA200 = { ...payload("unapplied-a-200"), syncedAt: 200 };
  const unappliedB200 = { ...payload("unapplied-b-200"), syncedAt: 200 };
  const unappliedC300 = { ...payload("unapplied-c-300"), syncedAt: 300 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const kvStore = new Map<string, unknown>();

  const makeWindow = () => ({
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey } as { derivedKey: CryptoKey } | null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    loadSyncSnapshots: function (provider: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
  });

  const windowA = makeWindow();
  const windowB = makeWindow();
  const windowC = makeWindow();

  await saveSyncBaseImpl.call(windowA as never, ancestor100, "github");
  await saveSyncBaseImpl.call(windowA as never, unappliedA200, "github");
  await saveSyncBaseImpl.call(windowB as never, unappliedB200, "github");
  await saveSyncBaseImpl.call(windowC as never, unappliedC300, "github");

  for (const [win, prev, written] of [
    [windowA, ancestor100, unappliedA200],
    [windowB, unappliedA200, unappliedB200],
    [windowC, unappliedB200, unappliedC300],
  ] as const) {
    win.state.securityState = "LOCKED";
    win.state.unlockedKey = null;
    await rollbackCancelledProviderBaseImpl.call(win as never, {
      provider: "github",
      prevBase: prev,
      writtenBase: written,
      initialConnection: connection as never,
      resourceId: "gist-1",
    });
  }

  // Fresh restart must unwind C(300) -> B(200) -> A(200) -> ancestor(100)
  // without collapsing A's and B's distinct 200 markers together.
  const restarted = makeWindow();
  await reconcilePendingCancellationRollbackImpl.call(restarted as never, "github");

  const finalBase = await loadSyncBaseImpl.call(restarted as never, "github");
  assert.equal(finalBase?.syncedAt, 100, "must unwind all three overlapping cancellations back to ancestor 100");
  assert.deepEqual(finalBase?.hosts, ancestor100.hosts);
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

test("reconcilePendingCancellationRollbackImpl selects rollback snapshot by saved writeTag when multiple snapshots share syncedAt", async (t) => {
  const { loadSyncSnapshotsImpl, readSyncBaseStrict, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const original100 = { ...payload("original-100"), syncedAt: 100 };
  const unappliedA100 = { ...payload("unapplied-a-100"), syncedAt: 100 };
  const cancelledB200 = { ...payload("cancelled-b-200"), syncedAt: 200 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const kvStore = new Map<string, unknown>();

  const makeWindow = () => ({
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey } as { derivedKey: CryptoKey } | null,
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
    loadSyncSnapshots: function (provider: CloudProvider) {
      return loadSyncSnapshotsImpl.call(this, provider);
    },
  });

  const windowA = makeWindow();
  const windowB = makeWindow();

  // 1. Original valid baseline @ 100 is persisted; Window A writes a DIFFERENT
  //    unapplied baseline also @ 100, then rolls it back to original100 so
  //    snapshot history contains [unappliedA@100, original@100] while the live
  //    baseline is original100.
  await saveSyncBaseImpl.call(windowA as never, original100, "github");
  const prevBaseForB = await readSyncBaseStrict(windowB as never, "github");
  assert.deepEqual(prevBaseForB?.hosts, original100.hosts);

  await saveSyncBaseImpl.call(windowA as never, unappliedA100, "github");
  await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase: original100,
    writtenBase: unappliedA100,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  await saveSyncBaseImpl.call(windowB as never, cancelledB200, "github");

  // 2. Window B locks and defers rollback with prevBase = original100 (bound to original's writeTag).
  windowB.state.securityState = "LOCKED";
  windowB.state.unlockedKey = null;
  await rollbackCancelledProviderBaseImpl.call(windowB as never, {
    provider: "github",
    prevBase: prevBaseForB,
    writtenBase: cancelledB200,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });

  // 4. Restart recovery must select original100 by writeTag, NOT unappliedA100!
  const restarted = makeWindow();
  await reconcilePendingCancellationRollbackImpl.call(restarted as never, "github");

  const finalBase = await loadSyncBaseImpl.call(restarted as never, "github");
  assert.equal(finalBase?.syncedAt, 100);
  assert.deepEqual(
    finalBase?.hosts,
    original100.hosts,
    "must restore original100 matched by writeTag rather than unappliedA100 sharing syncedAt=100",
  );
  assert.equal(await idbGetSyncBlob("netcatty.sync.pendingCancelRollback.github"), null);
});

test("rollbackCancelledProviderBaseImpl restores the actual replaced predecessor when an overlapping rollback finished before our write", async (t) => {
  const { readSyncBaseStrict, saveSyncBaseImpl } = await import("./syncAllStorageMethods.ts");
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const derivedKey = await globalThis.crypto.subtle.generateKey(
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"],
  );
  const original100 = { ...payload("original-100"), syncedAt: 100 };
  const unappliedA200 = { ...payload("unapplied-a-200"), syncedAt: 200 };
  const cancelledB300 = { ...payload("cancelled-b-300"), syncedAt: 300 };
  const connection = { provider: "github", status: "connected", resourceId: "gist-1" };
  const kvStore = new Map<string, unknown>();

  const makeWindow = () => ({
    state: {
      securityState: "UNLOCKED",
      unlockedKey: { derivedKey },
      providers: { github: connection },
    },
    clearSyncAnchor: () => {},
    loadFromStorage: (key: string) => kvStore.get(key) ?? null,
    saveToStorage: (key: string, value: unknown) => { kvStore.set(key, value); },
    removeFromStorage: (key: string) => { kvStore.delete(key); },
    syncBaseKey: (provider: string) => "base:" + provider,
    syncSnapshotsKey: (provider: string) => "snaps:" + provider,
    convergentProviderBaselineKey: (provider: string) => "baseline:" + provider,
  });

  const windowA = makeWindow();
  const windowB = makeWindow();

  // 1. Original 100 saved; Window A writes unapplied 200; Window B snapshots stale 200.
  await saveSyncBaseImpl.call(windowA as never, original100, "github");
  await saveSyncBaseImpl.call(windowA as never, unappliedA200, "github");
  const stalePrevForB = await readSyncBaseStrict(windowB as never, "github");
  assert.equal(stalePrevForB?.syncedAt, 200);

  // 2. Window A finishes rolling back 200 -> original 100 BEFORE Window B writes 300.
  const rollbackA = await rollbackCancelledProviderBaseImpl.call(windowA as never, {
    provider: "github",
    prevBase: original100,
    writtenBase: unappliedA200,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.deepEqual(rollbackA, { ok: true });

  // 3. Window B writes 300 (actually replacing original100), then cancels and rolls back.
  await saveSyncBaseImpl.call(windowB as never, cancelledB300, "github");
  const rollbackB = await rollbackCancelledProviderBaseImpl.call(windowB as never, {
    provider: "github",
    prevBase: stalePrevForB,
    writtenBase: cancelledB300,
    initialConnection: connection as never,
    resourceId: "gist-1",
  });
  assert.deepEqual(rollbackB, { ok: true });

  // Must restore original100 (the predecessor B actually replaced), NOT stale unappliedA200!
  const finalBase = await loadSyncBaseImpl.call(windowB as never, "github");
  assert.equal(finalBase?.syncedAt, 100);
  assert.deepEqual(finalBase?.hosts, original100.hosts);
});
