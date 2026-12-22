const https = require("https");
const {
  resolveOutboundHttpAgent,
} = require("./httpNetworkProxyAgent.cjs");

// webdav and the AWS SDK pull in ~140 modules (~110 ms) that are only needed
// once a WebDAV/S3 sync actually runs, so load them on first use instead of at
// startup (this bridge is registered before the main window loads).
let webdavModule = null;
const loadWebdav = () => (webdavModule ??= require("webdav"));
let s3Module = null;
const loadS3 = () => (s3Module ??= require("@aws-sdk/client-s3"));
let nodeHttpHandlerModule = null;
const loadNodeHttpHandler = () => (nodeHttpHandlerModule ??= require("@smithy/node-http-handler"));

const SYNC_FILE_NAME = "netcatty-vault.json";
const DEFAULT_CONNECT_TIMEOUT_MS = 15_000;
const DEFAULT_METADATA_TIMEOUT_MS = 30_000;
const DEFAULT_TRANSFER_TIMEOUT_MS = 120_000;

/** @type {Map<string, { controller: AbortController, cancel: () => void }>} */
const activeRequests = new Map();

const createSyncCancelledError = () => {
  const err = new Error("Sync cancelled by user");
  err.code = "SYNC_CANCELLED";
  err.name = "AbortError";
  return err;
};

const createSyncTimeoutError = (prefix, operation, timeoutMs) => {
  const seconds = Math.max(1, Math.round(timeoutMs / 1000));
  const err = new Error(`${prefix} ${operation} timed out after ${seconds}s`);
  err.code = "SYNC_TIMEOUT";
  return err;
};

const isAbortLikeError = (error) => {
  if (!error || typeof error !== "object") return false;
  // Check structured abort/timeout markers only — never substring-match "abort"
  // on ordinary error messages (e.g. "WebDAV replace aborted: ...").
  return (
    error.code === "SYNC_CANCELLED" ||
    error.code === "SYNC_TIMEOUT" ||
    error.code === "ABORT_ERR" ||
    error.name === "AbortError"
  );
};

const createRequestAbortContext = ({ requestId, timeoutMs, externalSignal, senderId } = {}) => {
  const controller = new AbortController();
  let cancelled = false;
  let timedOut = false;

  const cancel = () => {
    if (controller.signal.aborted) return;
    cancelled = true;
    controller.abort(createSyncCancelledError());
  };

  let onExternalAbort = null;
  if (externalSignal) {
    if (externalSignal.aborted) {
      cancel();
    } else {
      onExternalAbort = () => cancel();
      externalSignal.addEventListener("abort", onExternalAbort, { once: true });
    }
  }

  let timer = null;
  if (timeoutMs && timeoutMs > 0) {
    timer = setTimeout(() => {
      if (controller.signal.aborted) return;
      timedOut = true;
      controller.abort(new Error(`Request timed out after ${timeoutMs}ms`));
    }, timeoutMs);
    if (typeof timer.unref === "function") timer.unref();
  }

  if (requestId) {
    activeRequests.set(requestId, { controller, cancel, senderId: senderId ?? null });
  }

  const cleanup = () => {
    if (timer) clearTimeout(timer);
    if (externalSignal && onExternalAbort) {
      externalSignal.removeEventListener("abort", onExternalAbort);
    }
    if (requestId) {
      const current = activeRequests.get(requestId);
      if (current && current.controller === controller) {
        activeRequests.delete(requestId);
      }
    }
  };

  return {
    signal: controller.signal,
    wasCancelled: () => cancelled,
    wasTimedOut: () => timedOut,
    cleanup,
  };
};

const cancelCloudSyncRequest = (requestId, senderId = null) => {
  if (requestId) {
    const entry = activeRequests.get(requestId);
    if (!entry) return { cancelled: 0 };
    if (senderId !== null && entry.senderId !== null && entry.senderId !== senderId) {
      return { cancelled: 0 };
    }
    entry.cancel();
    activeRequests.delete(requestId);
    return { cancelled: 1 };
  }
  let cancelled = 0;
  for (const [id, entry] of activeRequests.entries()) {
    if (senderId !== null && entry.senderId !== null && entry.senderId !== senderId) {
      continue;
    }
    entry.cancel();
    activeRequests.delete(id);
    cancelled += 1;
  }
  return { cancelled };
};

/**
 * Some WebDAV servers (esp. lightweight / local ones) overwrite existing
 * files without truncating when the new body is shorter. That leaves trailing
 * non-whitespace bytes from the previous longer body and breaks JSON.parse
 * (#2223).
 *
 * Strategy:
 * 1) Prefer fixed-name temp PUT + MOVE (atomic, exact size) when supported.
 * 2) Otherwise in-place PUT padded with spaces to at least the previous
 *    length, then re-read and verify JSON. Retry with a larger pad if a
 *    concurrent writer grew the file (stale-length race). JSON.parse
 *    ignores trailing whitespace, so the canonical path never needs DELETE.
 */
const serializeSyncedFileBody = (syncedFile) =>
  Buffer.from(JSON.stringify(syncedFile), "utf8");

const safeDeleteWebdavPath = async (client, path, signal) => {
  if (signal?.aborted) return;
  try {
    if (await client.exists(path, signal ? { signal } : undefined)) {
      await client.deleteFile(path, signal ? { signal } : undefined);
    }
  } catch {
    // Best-effort cleanup only (temp files).
  }
};

/** Pad body with spaces so non-truncating PUTs cannot leave garbage. */
const padBodyToAtLeast = (bodyBuffer, minLength) => {
  if (!minLength || minLength <= bodyBuffer.length) return bodyBuffer;
  return Buffer.concat([bodyBuffer, Buffer.alloc(minLength - bodyBuffer.length, 0x20)]);
};

/**
 * Strict upload check: remote must be exactly the intended body, optionally
 * followed only by whitespace. Do NOT use parseSyncedFileJson here — that
 * helper intentionally recovers trailing garbage on download.
 */
const remoteMatchesUploadedBody = (remoteText, bodyBuffer) => {
  const bodyText = bodyBuffer.toString("utf8");
  if (!remoteText.startsWith(bodyText)) return false;
  return /^\s*$/.test(remoteText.slice(bodyText.length));
};

const extractWebdavStatInfo = (rawStat) => {
  if (!rawStat || typeof rawStat !== "object") return null;
  const data = rawStat.data && typeof rawStat.data === "object" ? rawStat.data : rawStat;
  const size = typeof data.size === "number" ? data.size : Number(data.size);
  const etag =
    typeof data.etag === "string" && data.etag
      ? data.etag
      : typeof rawStat.headers?.etag === "string" && rawStat.headers.etag
        ? rawStat.headers.etag
        : undefined;
  return {
    size: Number.isFinite(size) && size >= 0 ? size : null,
    etag,
  };
};

const readTempByteLength = async (client, path, signal) => {
  const reqOpts = signal ? { signal } : undefined;
  if (typeof client.stat === "function") {
    try {
      const rawStat = await client.stat(path, reqOpts);
      const info = extractWebdavStatInfo(rawStat);
      if (info && info.size !== null) return info.size;
    } catch (error) {
      if (signal?.aborted || isAbortLikeError(error)) throw error;
      if (error?.status === 404 || error?.response?.status === 404) return 0;
    }
  }
  return readExistingByteLengthStrict(client, path, signal);
};

const readExistingByteLengthStrict = async (client, path, signal) => {
  const reqOpts = signal ? { signal } : undefined;
  let exists = false;
  try {
    exists = await client.exists(path, reqOpts);
  } catch (error) {
    if (signal?.aborted || isAbortLikeError(error)) throw error;
    throw new Error(
      `WebDAV replace aborted: could not check existing file (${
        error instanceof Error ? error.message : String(error)
      })`
    );
  }
  if (!exists) return 0;
  try {
    const existing = await client.getFileContents(path, {
      format: "text",
      ...(signal ? { signal } : {}),
    });
    if (existing == null) return 0;
    return Buffer.byteLength(String(existing), "utf8");
  } catch (error) {
    if (signal?.aborted || isAbortLikeError(error)) throw error;
    throw new Error(
      `WebDAV replace aborted: could not read existing file length (${
        error instanceof Error ? error.message : String(error)
      })`
    );
  }
};

const readRemoteText = async (client, path, signal) => {
  const remote = await client.getFileContents(path, {
    format: "text",
    details: true,
    ...(signal ? { signal } : {}),
  });
  return { text: String(remote.data ?? ""), etag: remote.headers.etag || undefined };
};

const putWebdavFileReplacing = async (client, path, bodyBuffer, { signal } = {}) => {
  // Fixed temp name so failed cleanups cannot accumulate one full vault per sync.
  const tmpPath = `${path}.tmp`;
  const reqOpts = signal ? { signal } : {};

  // Optional atomic path: pad temp (in case a stale non-truncated .tmp remains),
  // MOVE into place, then verify via lightweight PROPFIND stat (falling back to
  // full readback only when stat is unavailable or reports a mismatched length).
  try {
    let tmpMinLen = 0;
    try {
      tmpMinLen = await readTempByteLength(client, tmpPath, signal);
    } catch (err) {
      if (signal?.aborted || isAbortLikeError(err)) throw err;
      tmpMinLen = 0;
    }
    const tmpPayload = padBodyToAtLeast(bodyBuffer, tmpMinLen);
    await client.putFileContents(tmpPath, tmpPayload, {
      overwrite: true,
      ...reqOpts,
    });
    await client.moveFile(tmpPath, path, { overwrite: true, ...reqOpts });

    if (typeof client.stat === "function") {
      try {
        const movedStat = await client.stat(path, reqOpts);
        const info = extractWebdavStatInfo(movedStat);
        if (info && info.size === tmpPayload.length) {
          // Verify that the moved file actually contains THIS upload (guards
          // against concurrent equal-sized `.tmp` overwrites AND tail truncation
          // / corruption) using lightweight 512-byte head + tail Range probes.
          const headLen = Math.min(512, bodyBuffer.length);
          const expectedHead = bodyBuffer.subarray(0, headLen).toString("utf8");
          const headRes = await client.getFileContents(path, {
            format: "text",
            details: true,
            headers: { Range: `bytes=0-${headLen - 1}` },
            ...reqOpts,
          });
          const headText = String(headRes?.data ?? "");
          const headEtag = headRes?.headers?.etag || undefined;
          const rangeEtag = headEtag || info.etag;
          if (headRes?.status === 206) {
            if (headText === expectedHead) {
              if (tmpPayload.length <= headLen) {
                return rangeEtag;
              }
              // Probe the end of the actual JSON body (not trailing whitespace
              // padding) and require a matching ETag across both Range GETs so
              // a concurrent replacement between probes cannot mix revisions.
              const tailStart = Math.max(headLen, bodyBuffer.length - 512);
              const tailEnd = bodyBuffer.length - 1;
              const expectedTail = bodyBuffer.subarray(tailStart, tailEnd + 1).toString("utf8");
              const tailRes = await client.getFileContents(path, {
                format: "text",
                details: true,
                headers: { Range: `bytes=${tailStart}-${tailEnd}` },
                ...reqOpts,
              });
              const tailText = String(tailRes?.data ?? "");
              const tailEtag = tailRes?.headers?.etag || undefined;
              const normalizeEtag = (value) =>
                String(value || "").trim().replace(/^W\//i, "").replace(/^"+|"+$/g, "");
              const normHeadEtag = normalizeEtag(headEtag);
              const normTailEtag = normalizeEtag(tailEtag);
              const normStatEtag = normalizeEtag(info.etag);
              const sameRevision =
                Boolean(normHeadEtag) &&
                Boolean(normTailEtag) &&
                normHeadEtag === normTailEtag &&
                (!normStatEtag || normHeadEtag === normStatEtag);
              if (tailRes?.status === 206 && sameRevision && tailText === expectedTail) {
                return tailEtag;
              }
              if (tailRes?.status !== 206 && remoteMatchesUploadedBody(tailText, bodyBuffer)) {
                return tailEtag || rangeEtag;
              }
            }
            // Head/tail mismatch, missing ETag, or revision changed mid-probe;
            // fall through to padded in-place PUT.
          } else if (remoteMatchesUploadedBody(headText, bodyBuffer)) {
            // Server ignored Range and returned 200 OK with the full body.
            return rangeEtag;
          }
          // Skip a second full-body GET below; we already inspected the destination.
          throw new Error("WebDAV atomic MOVE verification mismatch");
        }
      } catch (err) {
        if (signal?.aborted || isAbortLikeError(err)) throw err;
        if (err instanceof Error && err.message === "WebDAV atomic MOVE verification mismatch") {
          throw err;
        }
        // Fall through to full readback verification below.
      }
    }

    const moved = await readRemoteText(client, path, signal);
    if (remoteMatchesUploadedBody(moved.text, bodyBuffer)) {
      return moved.etag;
    }
  } catch (err) {
    if (signal?.aborted || isAbortLikeError(err)) throw err;
    // fall through to padded in-place PUT
  }
  await safeDeleteWebdavPath(client, tmpPath, signal);

  // Keep the canonical path visible. Pad + strict verify so non-truncating
  // servers and concurrent writers that grow the remote cannot leave garbage.
  let minLen = await readExistingByteLengthStrict(client, path, signal);
  for (let attempt = 0; attempt < 3; attempt++) {
    const payload = padBodyToAtLeast(bodyBuffer, minLen);
    await client.putFileContents(path, payload, { overwrite: true, ...reqOpts });
    let remote;
    try {
      remote = await readRemoteText(client, path, signal);
    } catch (error) {
      if (signal?.aborted || isAbortLikeError(error)) throw error;
      throw new Error(
        `WebDAV upload verification failed: could not re-read file (${
          error instanceof Error ? error.message : String(error)
        })`
      );
    }
    if (remoteMatchesUploadedBody(remote.text, bodyBuffer)) {
      return remote.etag;
    }
    minLen = Math.max(minLen, Buffer.byteLength(remote.text, "utf8"), bodyBuffer.length);
  }
  throw new Error(
    "WebDAV upload verification failed: remote file still does not match uploaded body after padded PUT"
  );
};

/**
 * Recover from trailing garbage left by non-truncating WebDAV PUT overwrites.
 * Node/V8 reports: "Unexpected non-whitespace character after JSON at position N".
 */
const parseSyncedFileJson = (raw) => {
  const text = String(raw ?? "");
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    const match = /Unexpected non-whitespace character after JSON at position (\d+)/i.exec(
      message
    );
    if (match) {
      const pos = Number(match[1]);
      if (Number.isFinite(pos) && pos > 0 && pos <= text.length) {
        return JSON.parse(text.slice(0, pos));
      }
    }
    throw error;
  }
};

let electronModuleRef = null;

const isHttpsEndpoint = (endpoint) => {
  try {
    return new URL(endpoint).protocol === "https:";
  } catch {
    return true;
  }
};

const resolveCloudSyncTransportAgent = async (targetUrl, allowInsecure = false) => {
  const session = electronModuleRef?.session?.defaultSession || null;
  const agent = await resolveOutboundHttpAgent(targetUrl, {
    session,
    rejectUnauthorized: allowInsecure ? false : undefined,
  });
  if (agent) return agent;
  if (allowInsecure && isHttpsEndpoint(targetUrl)) {
    return new https.Agent({ rejectUnauthorized: false });
  }
  return undefined;
};

const assignTransportAgent = (extraOpts, endpoint, agent) => {
  if (!agent) return;
  if (isHttpsEndpoint(endpoint)) {
    extraOpts.httpsAgent = agent;
  } else {
    extraOpts.httpAgent = agent;
  }
};

const normalizeEndpoint = (endpoint) => {
  const trimmed = String(endpoint || "").trim();
  if (!trimmed) return trimmed;
  if (!/^https?:\/\//i.test(trimmed)) {
    return `https://${trimmed}`;
  }
  return trimmed;
};

const ensureLeadingSlash = (value) => (value.startsWith("/") ? value : `/${value}`);

const toBodyString = async (body, signal) => {
  if (!body) return "";
  if (signal?.aborted) throw createSyncCancelledError();
  if (typeof body === "string") return body;
  if (Buffer.isBuffer(body)) return body.toString("utf8");
  if (body instanceof Uint8Array) return Buffer.from(body).toString("utf8");
  if (typeof body.transformToString === "function") {
    if (!signal) return await body.transformToString();
    return await new Promise((resolve, reject) => {
      const onAbort = () => {
        try { body.destroy?.(); } catch { /* ignore */ }
        reject(createSyncCancelledError());
      };
      if (signal.aborted) {
        onAbort();
        return;
      }
      signal.addEventListener("abort", onAbort, { once: true });
      Promise.resolve(body.transformToString())
        .then(
          (val) => {
            signal.removeEventListener("abort", onAbort);
            resolve(val);
          },
          (err) => {
            signal.removeEventListener("abort", onAbort);
            reject(err);
          },
        );
    });
  }
  if (typeof body.on === "function") {
    return await new Promise((resolve, reject) => {
      let data = "";
      const onAbort = () => {
        try { body.destroy?.(); } catch { /* ignore */ }
        reject(createSyncCancelledError());
      };
      if (signal) {
        if (signal.aborted) {
          onAbort();
          return;
        }
        signal.addEventListener("abort", onAbort, { once: true });
      }
      const cleanup = () => {
        if (signal) signal.removeEventListener("abort", onAbort);
      };
      body.on("data", (chunk) => {
        data += chunk.toString();
      });
      body.on("end", () => {
        cleanup();
        resolve(data);
      });
      body.on("error", (err) => {
        cleanup();
        reject(err);
      });
    });
  }
  throw new Error("Unsupported S3 response body");
};

const buildError = (message, details) => {
  const err = new Error(message);
  err.cause = details;
  return err;
};

// Per RFC 7617, Basic Auth credentials must be UTF-8 encoded before base64.
// The upstream `webdav` package routes through `base-64`, which encodes as
// Latin1 — silently corrupting non-ASCII characters (e.g. `ö`, `ä`) and
// causing 401s against servers that follow the spec, like Hetzner Storage
// Box (#891). We build the header ourselves to avoid that path.
const buildBasicAuthHeader = (username, password) =>
  "Basic " +
  Buffer.from(`${username || ""}:${password || ""}`, "utf8").toString("base64");

const buildWebdavClient = async (config) => {
  if (!config) throw new Error("Missing WebDAV config");
  const { createClient, AuthType } = loadWebdav();
  const endpoint = normalizeEndpoint(config.endpoint);
  const extraOpts = {};
  const agent = await resolveCloudSyncTransportAgent(endpoint, Boolean(config.allowInsecure));
  assignTransportAgent(extraOpts, endpoint, agent);
  if (config.authType === "token") {
    return createClient(endpoint, {
      authType: AuthType.Token,
      token: {
        access_token: config.token || "",
        token_type: "Bearer",
      },
      ...extraOpts,
    });
  }
  if (config.authType === "digest") {
    return createClient(endpoint, {
      authType: AuthType.Digest,
      username: config.username || "",
      password: config.password || "",
      ...extraOpts,
    });
  }
  return createClient(endpoint, {
    authType: AuthType.None,
    headers: {
      Authorization: buildBasicAuthHeader(config.username, config.password),
    },
    ...extraOpts,
  });
};

const getWebdavPath = () => ensureLeadingSlash(SYNC_FILE_NAME);

const buildS3Client = async (config, { requestTimeoutMs = DEFAULT_TRANSFER_TIMEOUT_MS } = {}) => {
  const clientOptions = {
    region: config.region,
    endpoint: normalizeEndpoint(config.endpoint),
    forcePathStyle: config.forcePathStyle ?? true,
    requestChecksumCalculation: "WHEN_REQUIRED",
    responseChecksumValidation: "WHEN_REQUIRED",
    credentials: {
      accessKeyId: config.accessKeyId,
      secretAccessKey: config.secretAccessKey,
      sessionToken: config.sessionToken,
    },
  };

  const endpoint = clientOptions.endpoint || "https://s3.amazonaws.com";
  const agent = await resolveCloudSyncTransportAgent(endpoint, Boolean(config.allowInsecure));
  const handlerOpts = {
    connectionTimeout: DEFAULT_CONNECT_TIMEOUT_MS,
    socketTimeout: requestTimeoutMs,
    requestTimeout: requestTimeoutMs,
  };
  assignTransportAgent(handlerOpts, endpoint, agent);

  const { NodeHttpHandler } = loadNodeHttpHandler();
  class S3SyncHttpHandler extends NodeHttpHandler {
    async handle(request, options) {
      const result = await super.handle(request, options);
      // Smithy may clear the deferred socket timer as soon as headers arrive.
      // Keep an idle timeout on the body, including SDK-consumed error bodies.
      const body = result.response.body;
      body.setTimeout(requestTimeoutMs, () => {
        body.destroy(new Error("S3 response timed out waiting for more data"));
      });
      return result;
    }
  }
  clientOptions.requestHandler = new S3SyncHttpHandler(handlerOpts);

  const { S3Client } = loadS3();
  return new S3Client(clientOptions);
};

const getS3ObjectKey = (config) => {
  const prefix = String(config.prefix || "").trim().replace(/^\/+|\/+$/g, "");
  if (!prefix) return SYNC_FILE_NAME;
  return `${prefix}/${SYNC_FILE_NAME}`;
};

const isS3NotFound = (error) => error?.$metadata?.httpStatusCode === 404;
const isS3AccessDenied = (error) => error?.$metadata?.httpStatusCode === 403;

const wrapWebdavError = (operation, error, config, abortCtx, timeoutMs) => {
  if (abortCtx?.wasCancelled()) return createSyncCancelledError();
  if (abortCtx?.wasTimedOut()) {
    return createSyncTimeoutError("WebDAV", operation, timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS);
  }
  const message = error instanceof Error ? error.message : String(error);
  const details = {
    operation,
    endpoint: normalizeEndpoint(config?.endpoint),
    authType: config?.authType,
    status: error?.status || error?.response?.status,
    statusText: error?.statusText || error?.response?.statusText,
    url: error?.url || error?.response?.url,
    method: error?.method,
    code: error?.code,
  };
  return buildError(`WebDAV ${operation} failed: ${message}`, details);
};

const wrapS3Error = (operation, error, config, abortCtx, timeoutMs) => {
  if (abortCtx?.wasCancelled()) return createSyncCancelledError();
  if (abortCtx?.wasTimedOut()) {
    return createSyncTimeoutError("S3", operation, timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS);
  }
  const message = error instanceof Error ? error.message : String(error);
  const details = {
    operation,
    endpoint: normalizeEndpoint(config?.endpoint),
    region: config?.region,
    bucket: config?.bucket,
    forcePathStyle: config?.forcePathStyle ?? true,
    allowInsecure: Boolean(config?.allowInsecure),
    code: error?.code || error?.name,
    status: error?.$metadata?.httpStatusCode,
  };
  return buildError(`S3 ${operation} failed: ${message}`, details);
};

const awaitWithAbort = (promise, abortCtx, onLateResolve) => {
  if (abortCtx.signal.aborted) {
    Promise.resolve(promise).then((val) => {
      if (onLateResolve) onLateResolve(val);
    }).catch(() => {});
    return Promise.reject(abortCtx.signal.reason || new Error("Aborted"));
  }
  return new Promise((resolve, reject) => {
    let settled = false;
    const onAbort = () => {
      if (settled) return;
      settled = true;
      reject(abortCtx.signal.reason || new Error("Aborted"));
    };
    abortCtx.signal.addEventListener("abort", onAbort, { once: true });
    Promise.resolve(promise).then(
      (val) => {
        abortCtx.signal.removeEventListener("abort", onAbort);
        if (settled) {
          if (onLateResolve) onLateResolve(val);
          return;
        }
        settled = true;
        resolve(val);
      },
      (err) => {
        abortCtx.signal.removeEventListener("abort", onAbort);
        if (settled) return;
        settled = true;
        reject(err);
      }
    );
  });
};

const handleWebdavInitialize = async (config, options = {}) => {
  const timeoutMs = options.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  try {
    const client = await awaitWithAbort(buildWebdavClient(config), abortCtx);
    const path = getWebdavPath();
    await client.exists(path, { signal: abortCtx.signal });
    return { resourceId: path };
  } catch (error) {
    throw wrapWebdavError("initialize", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
  }
};

const handleWebdavUpload = async (config, syncedFile, options = {}) => {
  const timeoutMs = options.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  try {
    const client = await awaitWithAbort(buildWebdavClient(config), abortCtx);
    const path = getWebdavPath();
    const body = serializeSyncedFileBody(syncedFile);
    const etag = await putWebdavFileReplacing(client, path, body, { signal: abortCtx.signal });
    return { resourceId: path, etag };
  } catch (error) {
    throw wrapWebdavError("upload", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
  }
};

const handleWebdavDownload = async (config, etag, options = {}) => {
  const timeoutMs = options.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  try {
    const client = await awaitWithAbort(buildWebdavClient(config), abortCtx);
    const path = getWebdavPath();
    const result = await client.getFileContents(path, {
      format: "text",
      details: true,
      signal: abortCtx.signal,
      ...(etag ? { headers: { "If-None-Match": etag } } : {}),
    });
    if (etag && result.status === 304) return { syncedFile: null, notModified: true };
    return {
      syncedFile: parseSyncedFileJson(result.data),
      etag: result.headers.etag || undefined,
    };
  } catch (error) {
    if (!abortCtx.wasCancelled() && !abortCtx.wasTimedOut() && error?.status === 404) {
      return { syncedFile: null };
    }
    throw wrapWebdavError("download", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
  }
};

const handleWebdavDelete = async (config, options = {}) => {
  const timeoutMs = options.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  try {
    const client = await awaitWithAbort(buildWebdavClient(config), abortCtx);
    const path = getWebdavPath();
    const exists = await client.exists(path, { signal: abortCtx.signal });
    if (!exists) return { ok: true };
    await client.deleteFile(path, { signal: abortCtx.signal });
    return { ok: true };
  } catch (error) {
    throw wrapWebdavError("delete", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
  }
};

const handleS3Initialize = async (config, options = {}) => {
  const { HeadObjectCommand } = loadS3();
  if (!config) throw new Error("Missing S3 config");
  const timeoutMs = options.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  let client = null;
  const key = getS3ObjectKey(config);
  try {
    client = await awaitWithAbort(
      buildS3Client(config, { requestTimeoutMs: timeoutMs }),
      abortCtx,
      (lateClient) => lateClient?.destroy?.()
    );
    await client.send(
      new HeadObjectCommand({ Bucket: config.bucket, Key: key }),
      { abortSignal: abortCtx.signal }
    );
  } catch (error) {
    if (abortCtx.wasCancelled() || abortCtx.wasTimedOut()) {
      throw wrapS3Error("initialize", error, config, abortCtx, timeoutMs);
    }
    if (isS3NotFound(error)) {
      // Missing file is OK.
    } else if (isS3AccessDenied(error)) {
      throw buildError("S3 access denied", {
        operation: "initialize",
        endpoint: normalizeEndpoint(config.endpoint),
        region: config.region,
        bucket: config.bucket,
        forcePathStyle: config.forcePathStyle ?? true,
        allowInsecure: Boolean(config.allowInsecure),
        status: error?.$metadata?.httpStatusCode,
      });
    } else {
      throw wrapS3Error("initialize", error, config, abortCtx, timeoutMs);
    }
  } finally {
    abortCtx.cleanup();
    client?.destroy?.();
  }
  return { resourceId: key };
};

const handleS3Upload = async (config, syncedFile, options = {}) => {
  const { PutObjectCommand } = loadS3();
  if (!config) throw new Error("Missing S3 config");
  const timeoutMs = options.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  let client = null;
  const key = getS3ObjectKey(config);
  try {
    client = await awaitWithAbort(
      buildS3Client(config, { requestTimeoutMs: timeoutMs }),
      abortCtx,
      (lateClient) => lateClient?.destroy?.()
    );
    await client.send(
      new PutObjectCommand({
        Bucket: config.bucket,
        Key: key,
        Body: JSON.stringify(syncedFile),
        ContentType: "application/json",
      }),
      { abortSignal: abortCtx.signal }
    );
  } catch (error) {
    throw wrapS3Error("upload", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
    client?.destroy?.();
  }
  return { resourceId: key };
};

const handleS3Download = async (config, options = {}) => {
  const { GetObjectCommand } = loadS3();
  if (!config) throw new Error("Missing S3 config");
  const timeoutMs = options.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  let client = null;
  const key = getS3ObjectKey(config);
  try {
    client = await awaitWithAbort(
      buildS3Client(config, { requestTimeoutMs: timeoutMs }),
      abortCtx,
      (lateClient) => lateClient?.destroy?.()
    );
    const response = await client.send(
      new GetObjectCommand({ Bucket: config.bucket, Key: key }),
      { abortSignal: abortCtx.signal }
    );
    const text = await toBodyString(response.Body, abortCtx.signal);
    if (!text) return { syncedFile: null };
    return { syncedFile: JSON.parse(text) };
  } catch (error) {
    if (!abortCtx.wasCancelled() && !abortCtx.wasTimedOut() && isS3NotFound(error)) {
      return { syncedFile: null };
    }
    throw wrapS3Error("download", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
    client?.destroy?.();
  }
};

const handleS3Delete = async (config, options = {}) => {
  const { DeleteObjectCommand } = loadS3();
  if (!config) throw new Error("Missing S3 config");
  const timeoutMs = options.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
  const abortCtx = createRequestAbortContext({
    requestId: options.requestId,
    timeoutMs,
    externalSignal: options.signal,
    senderId: options.senderId,
  });
  let client = null;
  const key = getS3ObjectKey(config);
  try {
    client = await awaitWithAbort(
      buildS3Client(config, { requestTimeoutMs: timeoutMs }),
      abortCtx,
      (lateClient) => lateClient?.destroy?.()
    );
    await client.send(
      new DeleteObjectCommand({ Bucket: config.bucket, Key: key }),
      { abortSignal: abortCtx.signal }
    );
  } catch (error) {
    if (!abortCtx.wasCancelled() && !abortCtx.wasTimedOut() && isS3NotFound(error)) {
      return { ok: true };
    }
    throw wrapS3Error("delete", error, config, abortCtx, timeoutMs);
  } finally {
    abortCtx.cleanup();
    client?.destroy?.();
  }
  return { ok: true };
};

const registerHandlers = (ipcMain, electronModule) => {
  electronModuleRef = electronModule || null;
  const senderIdFrom = (event) => event?.sender?.id ?? null;

  ipcMain.handle("netcatty:cloudSync:cancel", async (event, payload) => {
    return cancelCloudSyncRequest(payload?.requestId, senderIdFrom(event));
  });

  ipcMain.handle("netcatty:cloudSync:webdav:initialize", async (event, payload) => {
    return handleWebdavInitialize(payload?.config, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
  ipcMain.handle("netcatty:cloudSync:webdav:upload", async (event, payload) => {
    return handleWebdavUpload(payload?.config, payload?.syncedFile, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
  ipcMain.handle("netcatty:cloudSync:webdav:download", async (event, payload) => {
    return handleWebdavDownload(payload?.config, payload?.etag, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
  ipcMain.handle("netcatty:cloudSync:webdav:delete", async (event, payload) => {
    return handleWebdavDelete(payload?.config, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });

  ipcMain.handle("netcatty:cloudSync:s3:initialize", async (event, payload) => {
    return handleS3Initialize(payload?.config, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
  ipcMain.handle("netcatty:cloudSync:s3:upload", async (event, payload) => {
    return handleS3Upload(payload?.config, payload?.syncedFile, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
  ipcMain.handle("netcatty:cloudSync:s3:download", async (event, payload) => {
    return handleS3Download(payload?.config, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
  ipcMain.handle("netcatty:cloudSync:s3:delete", async (event, payload) => {
    return handleS3Delete(payload?.config, {
      requestId: payload?.requestId,
      timeoutMs: payload?.timeoutMs,
      senderId: senderIdFrom(event),
    });
  });
};

module.exports = {
  registerHandlers,
  // Shared abort/timeout helpers for main-process OAuth sync bridges
  DEFAULT_METADATA_TIMEOUT_MS,
  DEFAULT_TRANSFER_TIMEOUT_MS,
  createSyncCancelledError,
  createSyncTimeoutError,
  createRequestAbortContext,
  // Exposed for tests
  handleWebdavInitialize,
  handleWebdavUpload,
  handleWebdavDownload,
  handleS3Initialize,
  handleS3Upload,
  handleS3Download,
  cancelCloudSyncRequest,
  parseSyncedFileJson,
  putWebdavFileReplacing,
  buildBasicAuthHeader,
  buildS3Client,
};
