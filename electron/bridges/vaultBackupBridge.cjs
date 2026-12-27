const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const zlib = require("node:zlib");

const BACKUP_DIR_NAME = "vault-backups";
const BACKUP_FILE_PREFIX = "vault-backup-";
const BACKUP_FILE_EXT = ".json";

// The renderer is the untrusted input boundary for this bridge, so every
// piece of user-controlled data is validated before it reaches disk or
// propagates back into the UI. Keep these limits in sync with the
// renderer's `sanitizeLocalVaultBackupMaxCount` constants.
const MIN_MAX_COUNT = 1;
const MAX_MAX_COUNT = 100;
const DEFAULT_MAX_COUNT = 20;
// 25 MiB of COMPRESSED payload (see compressPayloadForBackup). AI chat
// history is part of local protective backups and a realistic vault can
// exceed 25 MiB of raw JSON while compressing to a few MiB. The value that
// matters for the disk-fill guard is the stored size, so the cap is applied
// to the gzip output that is actually encrypted and written. A payload
// exceeding this is either a runaway test harness or a misbehaving/
// compromised renderer; refusing here prevents disk-fill DoS.
const MAX_PAYLOAD_BYTES = 25 * 1024 * 1024;
// Raw UTF-8 JSON upper bound. The compressed cap above bounds disk usage;
// this separate, larger cap bounds what gzip may expand to during create or
// restore so a highly compressible payload cannot freeze or OOM the main
// process. It is intentionally several times the largest realistic vault.
const MAX_DECOMPRESSED_PAYLOAD_BYTES = 128 * 1024 * 1024;
const ALLOWED_REASONS = new Set(["app_version_change", "before_restore"]);
// Version strings are persisted and surfaced in the Settings UI, so they
// must not carry control chars that would break logs, parsing, or
// display. Keep alphanumerics + a handful of punctuation that covers
// SemVer-ish and prerelease tags.
const VERSION_STRING_PATTERN = /^[A-Za-z0-9._+\-]{1,64}$/;

function isPlainObject(value) {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

// Normalize a payload into a form that hashes stably across runs:
// - object keys sorted so JSON.stringify output is deterministic
// - undefined values dropped (they'd stringify as gaps anyway)
// - the TOP-LEVEL `syncedAt` timestamp is zeroed so semantically-equal
//   payloads produced seconds apart still dedupe. Nested `syncedAt`
//   fields (e.g. a future per-record mtime) are preserved — zeroing
//   them would silently collide two semantically-different payloads
//   into the same fingerprint and cause the version-change / protective
//   backup dedupe to drop a backup that should have been written.
//
// INVARIANT: array order is treated as semantically meaningful and is
// NOT canonicalized. Every domain array that flows through SyncPayload
// (hosts, keys, snippets, identities, portForwardingRules, …) is
// produced by a store that iterates its internal `Map`/`Set` in a
// stable, insertion-ordered way, so two semantically-equal payloads
// built in the same renderer session produce identical orderings. If a
// future refactor introduces a non-deterministic iteration source,
// fingerprints will flap and the dedupe will miss — sort at the
// producer, not here. Sorting inside the hash function would require
// choosing a stable key per array type and would silently hide
// intentionally-reordered payloads (user dragged a host in the list)
// as "the same backup," which would be a safety regression.
function normalizePayloadForHash(value, isRoot = true) {
  if (Array.isArray(value)) {
    return value.map((item) => normalizePayloadForHash(item, false));
  }
  if (isPlainObject(value)) {
    const entries = Object.entries(value)
      .filter(([, item]) => item !== undefined)
      .sort(([a], [b]) => a.localeCompare(b));
    return entries.reduce((acc, [entryKey, entryValue]) => {
      acc[entryKey] =
        isRoot && entryKey === "syncedAt"
          ? 0
          : normalizePayloadForHash(entryValue, false);
      return acc;
    }, {});
  }
  return value;
}

function stableStringify(value) {
  return JSON.stringify(normalizePayloadForHash(value));
}

function computePayloadFingerprint(payload) {
  return crypto
    .createHash("sha256")
    .update(stableStringify(payload))
    .digest("hex");
}

function buildPreview(payload) {
  const settings = payload?.settings;
  return {
    hostCount: Array.isArray(payload?.hosts) ? payload.hosts.length : 0,
    keyCount: Array.isArray(payload?.keys) ? payload.keys.length : 0,
    snippetCount: Array.isArray(payload?.snippets) ? payload.snippets.length : 0,
    noteCount: Array.isArray(payload?.notes) ? payload.notes.length : 0,
    identityCount: Array.isArray(payload?.identities) ? payload.identities.length : 0,
    portForwardingRuleCount: Array.isArray(payload?.portForwardingRules) ? payload.portForwardingRules.length : 0,
    // Chat sessions and settings travel in the same payload but were invisible
    // in the backup list; expose counts so a 0-host backup isn't mistaken for
    // an empty one.
    aiSessionCount: Array.isArray(payload?.aiSessions) ? payload.aiSessions.length : 0,
    settingCount: settings && typeof settings === 'object' && !Array.isArray(settings)
      ? Object.values(settings).filter((value) => value !== undefined && value !== null).length
      : 0,
  };
}

function toBackupSummary(record) {
  return {
    id: record.id,
    createdAt: record.createdAt,
    reason: record.reason,
    syncDataVersion: record.syncDataVersion,
    sourceAppVersion: record.sourceAppVersion,
    targetAppVersion: record.targetAppVersion,
    preview: record.preview,
    fingerprint: record.fingerprint,
  };
}

// Clamp an unvalidated maxCount to the supported range. Returns
// DEFAULT_MAX_COUNT for anything non-finite or non-numeric so callers
// without a configured retention still get a sane cap.
function sanitizeMaxCount(rawMaxCount) {
  const numeric = Number(rawMaxCount);
  if (!Number.isFinite(numeric) || numeric <= 0) return DEFAULT_MAX_COUNT;
  return Math.max(MIN_MAX_COUNT, Math.min(MAX_MAX_COUNT, Math.floor(numeric)));
}

function sanitizeReason(rawReason) {
  // Fall back to the "before_restore" default rather than throwing — the
  // default is the safer label for an unknown-cause backup, since it
  // implies "this was taken defensively" in the UI.
  if (typeof rawReason === "string" && ALLOWED_REASONS.has(rawReason)) {
    return rawReason;
  }
  return "before_restore";
}

function sanitizeOptionalVersionString(value) {
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  if (!trimmed) return undefined;
  if (!VERSION_STRING_PATTERN.test(trimmed)) return undefined;
  return trimmed;
}

// Sync data version is the integer that the CloudSyncManager increments
// on each successful cloud sync. Reject anything non-finite, non-positive,
// or non-integer so the persisted record only carries meaningful values.
function sanitizeOptionalSyncDataVersion(value) {
  if (typeof value !== "number" || !Number.isFinite(value)) return undefined;
  if (value < 1) return undefined;
  return Math.floor(value);
}

// Serialize and gzip the payload once. The compressed bytes are both what
// the size cap measures and what gets encrypted, so backups of a vault with
// large AI chat history stay small on disk. Serialization and compression run
// off the gzip worker, so a large history cannot block main-process IPC while
// it compresses. Throws on unserializable input (callers treat that as an
// oversized payload).
function gzipAsync(buffer) {
  return new Promise((resolve, reject) => {
    zlib.gzip(buffer, (error, result) => (error ? reject(error) : resolve(result)));
  });
}

function gunzipAsync(buffer) {
  return new Promise((resolve, reject) => {
    zlib.gunzip(
      buffer,
      { maxOutputLength: MAX_DECOMPRESSED_PAYLOAD_BYTES },
      (error, result) => (error ? reject(error) : resolve(result)),
    );
  });
}

async function compressPayloadForBackup(payload) {
  const raw = JSON.stringify(payload);
  const rawBytes = Buffer.byteLength(raw, "utf8");
  if (rawBytes > MAX_DECOMPRESSED_PAYLOAD_BYTES) {
    throw new VaultBackupTooLargeError(rawBytes);
  }
  return gzipAsync(Buffer.from(raw, "utf8"));
}

// Error thrown when the platform has no secure storage available. Backups
// would contain plaintext credentials (passwords, private keys, passphrases)
// in fields that SyncPayload carries unencrypted, so falling back to a
// plain-json file on disk would regress the vault's security posture below
// what the normal encrypted localStorage vault provides. We refuse rather
// than silently weaken the user's protection.
class VaultBackupEncryptionUnavailableError extends Error {
  constructor() {
    super(
      "Secure storage is unavailable on this platform; vault backups cannot be created or read safely.",
    );
    this.name = "VaultBackupEncryptionUnavailableError";
    this.code = "VAULT_BACKUP_ENCRYPTION_UNAVAILABLE";
  }
}

class VaultBackupTooLargeError extends Error {
  constructor(size) {
    super(
      `Vault backup payload exceeds maximum allowed size (${size} > ${MAX_PAYLOAD_BYTES}).`,
    );
    this.name = "VaultBackupTooLargeError";
    this.code = "VAULT_BACKUP_TOO_LARGE";
  }
}

function isSafeStorageAvailable(safeStorage) {
  return Boolean(safeStorage?.isEncryptionAvailable?.());
}

function encodePayload(compressed, safeStorage) {
  if (!isSafeStorageAvailable(safeStorage)) {
    throw new VaultBackupEncryptionUnavailableError();
  }
  return {
    encoding: "safeStorage-gzip-v1",
    data: safeStorage.encryptString(compressed.toString("base64")).toString("base64"),
  };
}

function decryptRecord(record, safeStorage) {
  if (!safeStorage?.decryptString || !isSafeStorageAvailable(safeStorage)) {
    throw new VaultBackupEncryptionUnavailableError();
  }
  try {
    return safeStorage.decryptString(Buffer.from(record.payloadData, "base64"));
  } catch (cause) {
    // IPC preserves the message, but not custom error properties.
    throw new Error("VAULT_BACKUP_DECRYPT_FAILED", { cause });
  }
}

async function decodePayload(record, safeStorage) {
  if (record.payloadEncoding === "safeStorage-gzip-v1") {
    const decrypted = decryptRecord(record, safeStorage);
    const compressed = Buffer.from(decrypted, "base64");
    return JSON.parse((await gunzipAsync(compressed)).toString("utf8"));
  }

  if (record.payloadEncoding === "safeStorage-v1") {
    // Backups written before gzip support store the raw JSON string.
    const decrypted = decryptRecord(record, safeStorage);
    return JSON.parse(decrypted);
  }

  // Legacy "plain-json-v1" records may exist from an earlier build; read
  // them once so users can migrate their data, but never write new ones.
  if (record.payloadEncoding === "plain-json-v1") {
    return JSON.parse(record.payloadData);
  }

  throw new Error(`Unsupported vault backup encoding: ${record.payloadEncoding}`);
}

// Upper bound for a backup file on disk. The plaintext payload is capped
// at MAX_PAYLOAD_BYTES on write; the encrypted-and-base64-encoded record
// plus JSON envelope inflates that by ~2x worst case (base64 adds ~33%,
// JSON formatting adds some, and the record metadata rounds up). A 2x
// multiplier leaves comfortable headroom for legitimate backups while
// still rejecting a 100+ MiB file that a user (or attacker) dropped
// into the backup directory manually.
const MAX_BACKUP_FILE_BYTES = MAX_PAYLOAD_BYTES * 2;

async function readBackupRecord(filePath) {
  // Refuse oversized files BEFORE readFile. `fs.readFile` buffers the
  // whole file into memory, so an attacker (or a corrupted state) that
  // places a huge file in the backup dir could OOM the renderer during
  // listBackups enumeration. Stat-then-read keeps the failure mode to
  // a cheap rejection.
  let stat;
  try {
    stat = await fs.promises.stat(filePath);
  } catch (error) {
    throw new Error(`Unable to stat vault backup ${filePath}: ${error instanceof Error ? error.message : String(error)}`);
  }
  if (stat.size > MAX_BACKUP_FILE_BYTES) {
    throw new VaultBackupTooLargeError(stat.size);
  }
  const raw = await fs.promises.readFile(filePath, "utf8");
  const parsed = JSON.parse(raw);
  if (!parsed || typeof parsed !== "object" || typeof parsed.id !== "string") {
    throw new Error(`Invalid vault backup record: ${filePath}`);
  }
  return parsed;
}

function isBackupFileName(fileName) {
  return fileName.startsWith(BACKUP_FILE_PREFIX) && fileName.endsWith(BACKUP_FILE_EXT);
}

// Standard names are `vault-backup-<createdAt>-<id>.json`. The id may itself
// contain hyphens (UUIDs), so createdAt is the first numeric segment only.
function parseBackupFileName(fileName) {
  if (!isBackupFileName(fileName)) return null;
  const body = fileName.slice(BACKUP_FILE_PREFIX.length, -BACKUP_FILE_EXT.length);
  const separator = body.indexOf("-");
  if (separator <= 0) return null;
  const createdAtRaw = body.slice(0, separator);
  if (!/^\d+$/.test(createdAtRaw)) return null;
  const id = body.slice(separator + 1);
  if (!id) return null;
  const createdAt = Number(createdAtRaw);
  if (!Number.isFinite(createdAt)) return null;
  return { createdAt, id };
}

function compareBackupOrder(aTime, aId, bTime, bId) {
  if (aTime !== bTime) return bTime - aTime;
  // Stable, deterministic tiebreak when two backups share a millisecond
  // (rapid successive creates, clock quantization). Without this the
  // retention trimmer's "delete the oldest" pass is order-dependent and
  // can drop a different record across list() → prune() passes.
  return String(bId || "").localeCompare(String(aId || ""));
}

async function listBackupFileEntries(dirPath) {
  await fs.promises.mkdir(dirPath, { recursive: true, mode: 0o700 });
  const entries = await fs.promises.readdir(dirPath, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    if (!entry.isFile()) continue;
    if (!isBackupFileName(entry.name)) continue;
    files.push({
      fileName: entry.name,
      filePath: path.join(dirPath, entry.name),
      parsed: parseBackupFileName(entry.name),
    });
  }
  return files;
}

function allBackupFileNamesAreStandard(files) {
  return files.every((entry) => entry.parsed);
}

function sortStandardBackupFiles(files) {
  return [...files].sort((a, b) => compareBackupOrder(
    a.parsed.createdAt,
    a.parsed.id,
    b.parsed.createdAt,
    b.parsed.id,
  ));
}

async function listBackupRecords(dirPath) {
  const files = await listBackupFileEntries(dirPath);
  const records = [];

  for (const entry of files) {
    try {
      const record = await readBackupRecord(entry.filePath);
      records.push({ record, filePath: entry.filePath });
    } catch (error) {
      console.warn("[vaultBackupBridge] Failed to parse backup:", entry.filePath, error);
    }
  }

  records.sort((a, b) => compareBackupOrder(
    Number(a.record.createdAt || 0),
    a.record.id,
    Number(b.record.createdAt || 0),
    b.record.id,
  ));

  return records;
}

function createVaultBackupService({ app, safeStorage, shell }) {
  if (!app?.getPath) {
    throw new Error("Electron app is unavailable.");
  }

  const getBackupDir = () => path.join(app.getPath("userData"), BACKUP_DIR_NAME);

  // Per-file summary cache so listBackups can skip re-reading multi-MB
  // payloadData blobs when the on-disk file has not changed.
  const summaryCache = new Map();

  const cacheKeyFor = (fileName, stat) => ({
    fileName,
    mtimeMs: Number(stat.mtimeMs),
    size: Number(stat.size),
  });

  const readCachedSummary = (fileName, stat) => {
    const cached = summaryCache.get(fileName);
    if (!cached) return null;
    if (cached.mtimeMs !== Number(stat.mtimeMs) || cached.size !== Number(stat.size)) {
      summaryCache.delete(fileName);
      return null;
    }
    return cached.summary;
  };

  const storeCachedSummary = (fileName, stat, summary) => {
    const key = cacheKeyFor(fileName, stat);
    summaryCache.set(fileName, { ...key, summary });
  };

  const forgetCachedFiles = (filePaths) => {
    for (const filePath of filePaths) {
      summaryCache.delete(path.basename(filePath));
    }
  };

  const pruneSummaryCache = (liveFileNames) => {
    for (const fileName of summaryCache.keys()) {
      if (!liveFileNames.has(fileName)) summaryCache.delete(fileName);
    }
  };

  async function readBackupSummary(entry) {
    let stat;
    try {
      stat = await fs.promises.stat(entry.filePath);
    } catch (error) {
      console.warn("[vaultBackupBridge] Failed to stat backup:", entry.filePath, error);
      summaryCache.delete(entry.fileName);
      return null;
    }
    if (stat.size > MAX_BACKUP_FILE_BYTES) {
      console.warn("[vaultBackupBridge] Failed to parse backup:", entry.filePath, new VaultBackupTooLargeError(stat.size));
      summaryCache.delete(entry.fileName);
      return null;
    }
    const cached = readCachedSummary(entry.fileName, stat);
    if (cached) return cached;
    try {
      const record = await readBackupRecord(entry.filePath);
      const summary = toBackupSummary(record);
      storeCachedSummary(entry.fileName, stat, summary);
      return summary;
    } catch (error) {
      console.warn("[vaultBackupBridge] Failed to parse backup:", entry.filePath, error);
      summaryCache.delete(entry.fileName);
      return null;
    }
  }

  async function readLatestBackupRecord(dirPath) {
    const files = await listBackupFileEntries(dirPath);
    if (!allBackupFileNamesAreStandard(files)) {
      const records = await listBackupRecords(dirPath);
      return records[0]?.record ?? null;
    }

    for (const entry of sortStandardBackupFiles(files)) {
      const cached = summaryCache.get(entry.fileName);
      if (cached?.summary) {
        try {
          const stat = await fs.promises.stat(entry.filePath);
          const summary = readCachedSummary(entry.fileName, stat);
          if (summary) {
            return {
              id: summary.id,
              createdAt: summary.createdAt,
              reason: summary.reason,
              syncDataVersion: summary.syncDataVersion,
              sourceAppVersion: summary.sourceAppVersion,
              targetAppVersion: summary.targetAppVersion,
              preview: summary.preview,
              fingerprint: summary.fingerprint,
            };
          }
        } catch {
          summaryCache.delete(entry.fileName);
        }
      }
      try {
        const record = await readBackupRecord(entry.filePath);
        try {
          const stat = await fs.promises.stat(entry.filePath);
          storeCachedSummary(entry.fileName, stat, toBackupSummary(record));
        } catch {
          // Cache is an optimization; a missing stat still lets dedupe proceed.
        }
        return record;
      } catch (error) {
        console.warn("[vaultBackupBridge] Failed to parse backup:", entry.filePath, error);
      }
    }
    return null;
  }

  async function newestPersistedCreatedAt(dirPath) {
    const files = await listBackupFileEntries(dirPath);
    let newest = 0;
    for (const entry of files) {
      if (entry.parsed?.createdAt > newest) newest = entry.parsed.createdAt;
      const cached = summaryCache.get(entry.fileName);
      const createdAt = Number(cached?.summary?.createdAt || 0);
      if (createdAt > newest) newest = createdAt;
    }
    return newest;
  }

  async function pruneBackups(dirPath, maxCount, protectedPath = null) {
    const sanitizedMaxCount = sanitizeMaxCount(maxCount);
    const files = await listBackupFileEntries(dirPath);
    pruneSummaryCache(new Set(files.map((entry) => entry.fileName)));
    const valid = [];
    for (const entry of files) {
      const summary = await readBackupSummary(entry);
      if (!summary) continue;
      valid.push({ filePath: entry.filePath, summary });
    }
    valid.sort((a, b) => compareBackupOrder(
      Number(a.summary.createdAt || 0),
      a.summary.id,
      Number(b.summary.createdAt || 0),
      b.summary.id,
    ));
    if (protectedPath) {
      const index = valid.findIndex((entry) => entry.filePath === protectedPath);
      if (index > 0) {
        const [created] = valid.splice(index, 1);
        valid.unshift(created);
      }
    }

    const toDelete = valid.slice(sanitizedMaxCount);
    let deletedCount = 0;
    const deletedPaths = [];
    for (const entry of toDelete) {
      try {
        await fs.promises.unlink(entry.filePath);
        deletedCount += 1;
        deletedPaths.push(entry.filePath);
      } catch (error) {
        console.warn("[vaultBackupBridge] Failed to delete old backup:", entry.filePath, error);
      }
    }
    forgetCachedFiles(deletedPaths);
    return {
      deletedCount,
      keptCount: Math.min(valid.length, sanitizedMaxCount),
    };
  }

  // Serialize backup mutations so two concurrent calls (version-change backup
  // running at startup + an explicit protective-before-restore triggered
  // by the user's click, etc.) observe each other's writes. Without this,
  // both observers would see an empty directory, compute the same
  // fingerprint, skip the dedupe, and write two identical files.
  let mutationLock = Promise.resolve();
  const mutate = (operation) => {
    const next = mutationLock.then(operation);
    mutationLock = next.catch(() => undefined);
    return next;
  };
  // Monotonically increasing `createdAt` per service instance. `Date.now()`
  // has 1ms resolution and back-to-back async calls (version-change backup
  // followed immediately by a protective backup) can land in the same
  // millisecond, producing ties that `listBackupRecords` cannot resolve
  // (the sort has no tiebreaker). Bumping ensures strict ordering so
  // callers always see the true newest record first.
  let lastCreatedAt = 0;

  return {
    isEncryptionAvailable() {
      return isSafeStorageAvailable(safeStorage);
    },

    async createBackup(options = {}) {
      return mutate(() => doCreateBackup(options));
    },

    async listBackups() {
      const dirPath = getBackupDir();
      const files = await listBackupFileEntries(dirPath);
      pruneSummaryCache(new Set(files.map((entry) => entry.fileName)));
      const summaries = [];
      for (const entry of files) {
        const summary = await readBackupSummary(entry);
        if (summary) summaries.push(summary);
      }
      summaries.sort((a, b) => compareBackupOrder(
        Number(a.createdAt || 0),
        a.id,
        Number(b.createdAt || 0),
        b.id,
      ));
      return summaries;
    },

    async readBackup(options = {}) {
      const backupId = typeof options.id === "string" ? options.id : "";
      if (!backupId) {
        throw new Error("Missing vault backup id.");
      }

      const dirPath = getBackupDir();
      const files = await listBackupFileEntries(dirPath);
      const directMatches = files.filter((entry) => entry.parsed?.id === backupId);
      for (const entry of directMatches) {
        let record;
        try {
          record = await readBackupRecord(entry.filePath);
        } catch {
          // A matching filename can still be unreadable; fall through to a
          // directory scan so a renamed or legacy record remains reachable.
          continue;
        }
        if (record.id !== backupId) continue;
        return {
          backup: toBackupSummary(record),
          payload: await decodePayload(record, safeStorage),
        };
      }

      const records = await listBackupRecords(dirPath);
      const match = records.find(({ record }) => record.id === backupId);
      if (!match) {
        throw new Error("Vault backup not found.");
      }

      return {
        backup: toBackupSummary(match.record),
        payload: await decodePayload(match.record, safeStorage),
      };
    },

    async trimBackups(options = {}) {
      return mutate(() => pruneBackups(getBackupDir(), options.maxCount));
    },

    async clearBackups() {
      return mutate(async () => {
        const dirPath = getBackupDir();
        await fs.promises.mkdir(dirPath, { recursive: true, mode: 0o700 });
        const entries = await fs.promises.readdir(dirPath, { withFileTypes: true });
        let deletedCount = 0;
        let failedCount = 0;
        for (const entry of entries) {
          // Include unreadable records and interrupted writes without reading
          // or decrypting them. Preserve unrelated files and directories.
          if (!entry.isFile() && !entry.isSymbolicLink()) continue;
          if (!entry.name.startsWith(BACKUP_FILE_PREFIX)) continue;
          if (!entry.name.endsWith(BACKUP_FILE_EXT)
            && !entry.name.includes(`${BACKUP_FILE_EXT}.tmp-`)) continue;
          try {
            await fs.promises.unlink(path.join(dirPath, entry.name));
            deletedCount += 1;
          } catch (error) {
            if (error.code !== "ENOENT") failedCount += 1;
          }
        }
        // Persist directory changes before reporting success, including on a
        // retry after a previous sync failure left no backup files to unlink.
        // Windows does not support opening directory handles this way.
        if (process.platform !== 'win32') {
          const dirHandle = await fs.promises.open(dirPath, 'r');
          try {
            await dirHandle.sync();
          } finally {
            await dirHandle.close();
          }
        }
        if (failedCount) throw new Error(`Could not delete ${failedCount} vault backup file(s).`);
        summaryCache.clear();
        return { deletedCount };
      });
    },

    async openBackupDir() {
      const dirPath = getBackupDir();
      await fs.promises.mkdir(dirPath, { recursive: true, mode: 0o700 });
      if (shell?.openPath) {
        const errorMessage = await shell.openPath(dirPath);
        if (errorMessage) {
          throw new Error(errorMessage);
        }
      }
      return {
        success: true,
        path: dirPath,
      };
    },
  };

  async function doCreateBackup(options) {
    const payload = options.payload;
    if (!payload || typeof payload !== "object" || Array.isArray(payload)) {
      throw new Error("Missing vault backup payload.");
    }

    // Refuse early when the payload is too large to prevent a
    // misbehaving or compromised renderer from filling the disk. The
    // check runs before any side effect so callers see a deterministic
    // failure rather than a partial write. The payload is compressed
    // first because gzip output is what gets encrypted and stored.
    let compressedPayload;
    try {
      compressedPayload = await compressPayloadForBackup(payload);
    } catch (error) {
      if (error instanceof VaultBackupTooLargeError) throw error;
      throw new VaultBackupTooLargeError(Infinity);
    }
    if (compressedPayload.length > MAX_PAYLOAD_BYTES) {
      throw new VaultBackupTooLargeError(compressedPayload.length);
    }

    // Refuse before doing anything side-effectful so callers get a clear
    // error rather than a silently-weakened plaintext backup.
    if (!isSafeStorageAvailable(safeStorage)) {
      throw new VaultBackupEncryptionUnavailableError();
    }

    const dirPath = getBackupDir();
    const latest = await readLatestBackupRecord(dirPath);
    const fingerprint = computePayloadFingerprint(payload);
    if (latest?.fingerprint === fingerprint) {
      return {
        created: false,
        backup: toBackupSummary(latest),
      };
    }

    let createdAt = Date.now();
    if (createdAt <= lastCreatedAt) createdAt = lastCreatedAt + 1;
    // A clock rollback across process restarts resets lastCreatedAt, while
    // existing backups keep their later timestamps. Floor against persisted
    // backups so the new protective snapshot cannot sort as the oldest file.
    const persistedNewest = await newestPersistedCreatedAt(dirPath);
    if (createdAt <= persistedNewest) createdAt = persistedNewest + 1;
    lastCreatedAt = createdAt;
    const id = crypto.randomUUID();
    const preview = buildPreview(payload);
    const encoded = encodePayload(compressedPayload, safeStorage);
    const record = {
      formatVersion: 1,
      id,
      createdAt,
      reason: sanitizeReason(options.reason),
      syncDataVersion: sanitizeOptionalSyncDataVersion(options.syncDataVersion),
      sourceAppVersion: sanitizeOptionalVersionString(options.sourceAppVersion),
      targetAppVersion: sanitizeOptionalVersionString(options.targetAppVersion),
      fingerprint,
      preview,
      payloadEncoding: encoded.encoding,
      payloadData: encoded.data,
    };

    const filePath = path.join(
      dirPath,
      `${BACKUP_FILE_PREFIX}${createdAt}-${id}${BACKUP_FILE_EXT}`,
    );
    // Durable atomic write: serialize to a sibling tmp file, fsync the
    // file's data+metadata to stable storage, rename into place, then
    // fsync the directory entry itself. Without the file fsync a system
    // crash between writeFile and rename can leave the OS with a
    // successfully-renamed entry whose data blocks are still only in
    // page cache — the file is visible but reads back as zeros or torn
    // content. Without the directory fsync the rename itself may not be
    // durable: on recovery listBackups sees an empty directory even
    // though the file's blocks made it to disk. Both matter for the
    // protective-before-restore case, where the user is about to
    // overwrite their vault and the safety net MUST survive a crash
    // between backup and restore.
    const tmpPath = `${filePath}.tmp-${crypto.randomUUID()}`;
    let tmpHandle;
    try {
      tmpHandle = await fs.promises.open(tmpPath, 'w', 0o600);
      await tmpHandle.writeFile(`${JSON.stringify(record, null, 2)}\n`);
      await tmpHandle.sync();
    } finally {
      if (tmpHandle) {
        try {
          await tmpHandle.close();
        } catch {
          /* ignore — close failure after successful sync still leaves
             data durable on disk */
        }
      }
    }
    try {
      await fs.promises.rename(tmpPath, filePath);
    } catch (renameError) {
      // Best-effort cleanup; swallow unlink errors so the rename error
      // surfaces to the caller.
      try {
        await fs.promises.unlink(tmpPath);
      } catch {
        /* ignore */
      }
      throw renameError;
    }
    // fsync the directory so the rename itself is durably recorded.
    // On Linux this is required; on macOS it is a no-op at the FS
    // layer but still safe and portable. On Windows fs.open on a
    // directory is not supported — the rename is durable as part of
    // NTFS's journal, so skip the sync there.
    if (process.platform !== 'win32') {
      let dirHandle;
      try {
        dirHandle = await fs.promises.open(dirPath, 'r');
        await dirHandle.sync();
      } catch (dirSyncError) {
        // Directory fsync is a defense-in-depth hardening step — if
        // the filesystem refuses (tmpfs, some network mounts) the
        // rename already happened and the file is reachable, so a
        // failure here should not abort the backup. Log so a
        // systematic issue is diagnosable.
        console.warn('[vaultBackupBridge] Directory fsync failed:', dirSyncError);
      } finally {
        if (dirHandle) {
          try {
            await dirHandle.close();
          } catch {
            /* ignore */
          }
        }
      }
    }

    try {
      const stat = await fs.promises.stat(filePath);
      storeCachedSummary(path.basename(filePath), stat, toBackupSummary(record));
    } catch {
      // Listing will refill the cache if this post-write stat fails.
    }

    // Keep the snapshot we just wrote even if retention is already full.
    await pruneBackups(dirPath, options.maxCount, filePath);

    return {
      created: true,
      backup: toBackupSummary(record),
    };
  }
}

function registerHandlers(ipcMain, electronModule) {
  const service = createVaultBackupService({
    app: electronModule?.app,
    safeStorage: electronModule?.safeStorage,
    shell: electronModule?.shell,
  });

  const BrowserWindow = electronModule?.BrowserWindow;

  // Broadcast a backup-changed event to every renderer so other windows
  // (notably the Settings window's backup list) can refresh without the
  // user manually navigating. Any successful create / trim path calls
  // this. Failures fall through silently — a dropped notification is
  // recoverable on the next manual refresh, while re-throwing here
  // would turn a harmless broadcast failure into a user-visible error.
  const broadcastBackupsChanged = () => {
    if (!BrowserWindow?.getAllWindows) return;
    try {
      for (const win of BrowserWindow.getAllWindows()) {
        if (win.isDestroyed?.()) continue;
        try {
          win.webContents?.send?.("netcatty:vaultBackups:changed");
        } catch (error) {
          console.warn("[vaultBackupBridge] Failed to notify window:", error);
        }
      }
    } catch (error) {
      console.warn("[vaultBackupBridge] Broadcast failed:", error);
    }
  };

  ipcMain.handle("netcatty:vaultBackups:capabilities", async () => {
    return { encryptionAvailable: service.isEncryptionAvailable() };
  });
  ipcMain.handle("netcatty:vaultBackups:create", async (_event, payload) => {
    const result = await service.createBackup(payload || {});
    // Only broadcast when a new record was actually written; a
    // deduped (created=false) return means the on-disk state did not
    // change, so other windows already show the latest backup.
    if (result?.created) {
      broadcastBackupsChanged();
    }
    return result;
  });
  ipcMain.handle("netcatty:vaultBackups:list", async () => {
    return service.listBackups();
  });
  ipcMain.handle("netcatty:vaultBackups:read", async (_event, payload) => {
    return service.readBackup(payload || {});
  });
  ipcMain.handle("netcatty:vaultBackups:trim", async (_event, payload) => {
    const result = await service.trimBackups(payload || {});
    if (result?.deletedCount) {
      broadcastBackupsChanged();
    }
    return result;
  });
  ipcMain.handle("netcatty:vaultBackups:clear", async () => {
    try {
      return await service.clearBackups();
    } finally {
      // Refresh every window after partial deletion as well as full success.
      broadcastBackupsChanged();
    }
  });
  ipcMain.handle("netcatty:vaultBackups:openDir", async () => {
    return service.openBackupDir();
  });
}

module.exports = {
  BACKUP_DIR_NAME,
  BACKUP_FILE_EXT,
  BACKUP_FILE_PREFIX,
  MAX_PAYLOAD_BYTES,
  MAX_DECOMPRESSED_PAYLOAD_BYTES,
  VaultBackupEncryptionUnavailableError,
  VaultBackupTooLargeError,
  buildPreview,
  computePayloadFingerprint,
  createVaultBackupService,
  registerHandlers,
};
